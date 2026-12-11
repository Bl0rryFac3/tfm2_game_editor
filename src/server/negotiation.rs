use crate::protocol::{Change, OfferAction, RecordId};
use serde_json::{json, Value};

pub(super) fn propose(contract: &Value, team: RecordId, name: &str, action: OfferAction, limits: Option<super::SigningPolicy>)
    -> Result<(Value, Vec<Change>), String>
{
    let bounds = if action == OfferAction::LimitWage {
        Some(limits.ok_or("set_offer_limits_first")?.bounds()?)
    } else { None };
    let mut after = contract.clone();
    let (variant, groups): (&str, &[&str]) = if contract.get("InContract").is_some() {
        ("InContract", &["transfer_requests", "recruit_requests"])
    } else if contract.get("FreeAgent").is_some() {
        ("FreeAgent", &["requests"])
    } else {
        return Err("unsupported_contract_shape".into());
    };
    let mut changes = Vec::new();
    for group in groups {
        let requests = after[variant][*group].as_array_mut().ok_or("unsupported_contract_shape")?;
        for request in requests.iter_mut().filter(|r| r["team_id"].as_u64() == Some(team as u64)) {
            let (label, target, replacement) = match action {
                OfferAction::LimitWage => {
                    if *group == "transfer_requests" { continue; }
                    let Some(paper) = request["phase"].as_array_mut().and_then(|p| p.last_mut()) else { continue };
                    if paper["state"] != "Waiting" { continue; }
                    let Some(wage) = paper.get_mut("weekly_salary") else { continue };
                    let replacement = bounds.as_ref().ok_or("set_offer_limits_first")?.clamp(wage)?;
                    if *wage == replacement { continue; }
                    ("limit_offer_wage", wage, replacement)
                }
                OfferAction::Accept => {
                    let Some(paper) = request["phase"].as_array_mut().and_then(|p| p.last_mut()) else { continue };
                    if paper["state"] != "Waiting" { continue; }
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
    fn wage_limit_only_changes_the_pending_weekly_wage() {
        let c = json!({"InContract":{"transfer_requests":[], "recruit_requests":[{
            "team_id":5,"phase":[{"state":"Waiting","weekly_salary":1500,"incentives":[20]}]}]}});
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
            "phase":[{"state":"Rejected"},{"state":"Waiting","fee":80}]});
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
}
