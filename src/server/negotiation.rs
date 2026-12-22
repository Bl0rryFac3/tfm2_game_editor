use crate::protocol::{Change, OfferAction, RecordId};
use serde_json::{json, Value};

pub(crate) fn check_response(contract: &Value, team: RecordId) -> Result<(&'static str, &'static [&'static str]), String> {
    if contract.as_object().is_none_or(|v| v.len() != 1) {
        return Err("unsupported_contract_shape".into());
    }
    let (variant, groups): (&str, &[&str]) = if contract.get("InContract").is_some() {
        ("InContract", &["transfer_requests", "recruit_requests"])
    } else if contract.get("FreeAgent").is_some() {
        ("FreeAgent", &["requests"])
    } else {
        return Err("unsupported_contract_shape".into());
    };
    // A counteroffer and an earlier outgoing round can both be Waiting.
    // News owns the response and creates the separate final approval item.
    // Check the latest round before considering any write for this club.
    for group in groups {
        let offers = contract[variant][*group].as_array().ok_or("unsupported_contract_shape")?;
        for request in offers.iter().filter(|r| r["team_id"].as_u64() == Some(team as u64)) {
            let Some(last) = request["phase"].as_array().and_then(|p| p.last()) else { continue };
            if last["state"] == "PendingFinalApproval" {
                return Err("offer_final_approval".into());
            }
            if *group != "transfer_requests" && last["state"] == "Waiting"
                && last["is_ask"] == true && last["is_draft"] == false {
                return Err("offer_reply_in_news".into());
            }
        }
    }
    Ok((variant, groups))
}

pub(crate) fn propose(contract: &Value, team: RecordId, name: &str, action: OfferAction, limits: Option<super::SigningPolicy>)
    -> Result<(Value, Vec<Change>), String>
{
    let (variant, groups) = check_response(contract, team)?;
    let bounds = if action == OfferAction::LimitWage {
        Some(limits.ok_or("set_offer_limits_first")?.bounds()?)
    } else { None };
    let mut after = contract.clone();
    let mut changes = Vec::new();
    for group in groups {
        let requests = after[variant][*group].as_array_mut().ok_or("unsupported_contract_shape")?;
        for request in requests.iter_mut().filter(|r| r["team_id"].as_u64() == Some(team as u64)) {
            let (label, target, replacement) = match action {
                OfferAction::LimitWage => {
                    if *group == "transfer_requests" { continue; }
                    let Some(paper) = request["phase"].as_array_mut().and_then(|p| p.last_mut()) else { continue };
                    if paper["state"] != "Waiting" { continue; }
                    // A waiting counteroffer can belong to the player. Only change
                    // a confirmed outgoing club wage, never a demand or a draft.
                    if paper["is_ask"] != false || paper["is_draft"] != false { continue; }
                    let Some(wage) = paper.get_mut("weekly_salary") else { continue };
                    let replacement = bounds.as_ref().ok_or("set_offer_limits_first")?.clamp(wage)?;
                    if *wage == replacement { continue; }
                    // TFM2 serializes offer wages as floats. Keep the original representation
                    // so strict readback of the entire contract can still detect other changes.
                    let replacement = if wage.is_f64() {
                        Value::from(replacement.as_f64().ok_or("wage_unavailable")?)
                    } else { replacement };
                    ("limit_offer_wage", wage, replacement)
                }
                OfferAction::Accept => {
                    let Some(paper) = request["phase"].as_array_mut().and_then(|p| p.last_mut()) else { continue };
                    if paper["state"] != "Waiting" { continue; }
                    if *group != "transfer_requests" &&
                        (paper["is_ask"] != false || paper["is_draft"] != false) { continue; }
                    ("accept_offer", &mut paper["state"], json!("Accepted"))
                }
                OfferAction::ClearCooldown => {
                    let (Some(last), Some(until)) = (request["last_date"].as_str(), request["cooldown_until"].as_str()) else { continue };
                    if until <= last { continue; }
                    let replacement = json!(last);
                    ("clear_cooldown", &mut request["cooldown_until"], replacement)
                }
            };
            changes.push(Change { name: name.to_owned(), label: label.into(),
                before: target.clone(), after: replacement.clone() });
            *target = replacement;
        }
    }
    if changes.is_empty() { return Err("no_matching_offer".into()); }
    Ok((after, changes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_offer_preserves_decimal_wages_for_full_contract_readback() {
        let original = json!({"FreeAgent": {"requests": [{
            "team_id": 0, "cooldown_until": null, "phase": [{
                "state": "Waiting", "weekly_salary": 2400000.0, "is_ask": false, "is_draft": false,
                "response_date": "2026-01-04", "incentives": []
            }]
        }]}});
        for (min, max, expected) in [(Some(9600000), None, 9600000.0), (None, Some(1800000), 1800000.0)] {
            let policy = super::super::SigningPolicy { min, max };
            let (updated, changes) = propose(&original, 0, "AKIMB0", OfferAction::LimitWage, Some(policy)).unwrap();
            let mut native = original.clone();
            native["FreeAgent"]["requests"][0]["phase"][0]["weekly_salary"] = json!(expected);
            assert_eq!(updated, native);
            assert_eq!(changes[0].after, json!(expected));
            assert!(propose(&updated, 0, "AKIMB0", OfferAction::LimitWage, Some(policy)).is_err());
        }
    }

    #[test]
    fn wage_limit_only_changes_the_pending_weekly_wage() {
        let c = json!({"InContract":{"transfer_requests":[], "recruit_requests":[{
            "team_id":5,"phase":[{"state":"Waiting","is_ask":false,"is_draft":false,"weekly_salary":1500,"incentives":[20]}]}]}});
        let limits = super::super::SigningPolicy { min: None, max: Some(1000) };
        let (updated, changes) = propose(&c, 5, "A", OfferAction::LimitWage, Some(limits)).unwrap();
        let mut expected = c.clone();
        expected["InContract"]["recruit_requests"][0]["phase"][0]["weekly_salary"] = json!(1000);
        assert_eq!(updated, expected);
        assert_eq!(changes.len(), 1);
        assert!(propose(&c, 5, "A", OfferAction::LimitWage, None).is_err());
    }

    #[test]
    fn only_selected_club_and_current_paper_are_changed() {
        let offer = json!({"team_id":5,"last_date":"2026-01-01","cooldown_until":"2026-01-05",
            "phase":[{"state":"Rejected"},{"state":"Waiting","is_ask":false,"is_draft":false,"fee":80}]});
        let mut rival = offer.clone();
        rival["team_id"] = json!(7);
        let c = json!({"FreeAgent":{"requests":[offer,rival]}});
        let (accepted, changes) = propose(&c, 5, "A", OfferAction::Accept, None).unwrap();
        let mut expected = c.clone();
        expected["FreeAgent"]["requests"][0]["phase"][1]["state"] = json!("Accepted");
        assert_eq!(accepted, expected);
        assert_eq!(changes.len(), 1);
        assert!(propose(&accepted, 5, "A", OfferAction::Accept, None).is_err());
        let (retry, _) = propose(&c, 5, "A", OfferAction::ClearCooldown, None).unwrap();
        let mut expected = c.clone();
        expected["FreeAgent"]["requests"][0]["cooldown_until"] = json!("2026-01-01");
        assert_eq!(retry, expected);
    }

    #[test]
    fn offer_limit_skips_player_demands_drafts_and_unknown_direction() {
        let limits = super::super::SigningPolicy { min: None, max: Some(1000) };
        for (ask, draft) in [(json!(true), json!(false)), (json!(false), json!(true)),
                             (Value::Null, json!(false)), (json!(false), Value::Null)] {
            let request = json!({"team_id":5, "kind":"Resign", "phase":[
                {"state":"Waiting","is_ask":false,"is_draft":false,"weekly_salary":1650.0},
                {"state":"Waiting","is_ask":ask,"is_draft":draft,"weekly_salary":1900.5}
            ]});
            let contract = json!({"InContract":{"transfer_requests":[],"recruit_requests":[request],"team_id":5}});
            let result = propose(&contract, 5, "A", OfferAction::LimitWage, Some(limits));
            let reason = if ask == true { "offer_reply_in_news" } else { "no_matching_offer" };
            assert_eq!(result.unwrap_err(), reason);
            assert_eq!(propose(&contract, 5, "A", OfferAction::Accept, None).unwrap_err(), reason);
        }
    }
}

#[cfg(test)]
mod response_tests {
    use super::*;
    #[test]
    fn selected_club_can_edit_its_new_round_even_if_a_rival_needs_approval() {
        let original = json!({"FreeAgent":{"requests":[
            {"team_id":2,"phase":[{"state":"PendingFinalApproval","is_ask":true,"is_draft":false}]},
            {"team_id":7,"phase":[
                {"state":"Waiting","is_ask":true,"is_draft":false,"weekly_salary":4000.0},
                {"state":"Waiting","is_ask":false,"is_draft":false,"weekly_salary":3500.0}
            ]}
        ]}});
        let limits = super::super::SigningPolicy { min: None, max: Some(3000) };
        let (updated, changes) = propose(&original, 7, "A", OfferAction::LimitWage, Some(limits)).unwrap();
        let mut expected = original;
        expected["FreeAgent"]["requests"][1]["phase"][1]["weekly_salary"] = json!(3000.0);
        assert_eq!(updated, expected);
        assert_eq!(changes.len(), 1);
    }

    #[test]
    fn protected_recruitment_blocks_partial_acceptance_of_transfer_terms() {
        let original = json!({"InContract":{
            "transfer_requests":[{"team_id":7,"phase":[{"state":"Waiting","fee":200}]}],
            "recruit_requests":[{"team_id":7,"phase":[{"state":"Waiting","is_ask":true,"is_draft":false}]}]
        }});
        assert_eq!(propose(&original, 7, "A", OfferAction::Accept, None).unwrap_err(), "offer_reply_in_news");
    }

    #[test]
    fn a_rejected_ask_can_still_use_the_existing_cooldown_action() {
        let original = json!({"FreeAgent":{"requests":[{"team_id":7,"last_date":"2026-01-04",
            "cooldown_until":"2026-01-07","phase":[{"state":"Rejected","is_ask":true,"is_draft":false}]}]}});
        let (actual, _) = propose(&original, 7, "A", OfferAction::ClearCooldown, None).unwrap();
        let mut expected = original;
        expected["FreeAgent"]["requests"][0]["cooldown_until"] = json!("2026-01-04");
        assert_eq!(actual, expected);
    }
}
