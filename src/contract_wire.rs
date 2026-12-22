//! Some TFM2 JSON writes parse a decimal through a u64 significand followed
//! by floating-point division. A shortest decimal can then land one ULP away.
//! Choose a spelling exact under *both* conversions. Never relax readback.
use serde::Serialize;
use serde_json::{ser::Formatter, Serializer, Value};
use std::io::{self, Write};

fn wire_decimal(value: f64) -> Option<String> {
    if value == 0. {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    // 17..19 significant digits fit u64. Powers up to 10^22 are exact.
    // Try nearby significands as well, inside the same rounding interval.
    for digits in (16..=18).chain((1..16).rev()) {
        let exp = format!("{:.digits$e}", value.abs());
        let (m, e) = exp.split_once('e')?;
        let power = digits as i32 - e.parse::<i32>().ok()?;
        if !(0..=22).contains(&power) {
            continue;
        }
        let m = m.replace('.', "").parse::<u64>().ok()?;
        let divisor = 10_f64.powi(power);
        for offset in [
            0, 1, -1, 2, -2, 4, -4, 8, -8, 16, -16, 32, -32, 64, -64, 128, -128, 256, -256, 512,
            -512,
        ] {
            let sig = m.checked_add_signed(offset)?;
            if sig as f64 / divisor != value.abs() {
                continue;
            }
            let candidate = format!("{}{sig}e-{power}", if value < 0. { "-" } else { "" });
            if candidate.parse::<f64>().ok() == Some(value) {
                return Some(candidate);
            }
        }
    }
    None
}
struct ContractFormat;
impl Formatter for ContractFormat {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        let s = wire_decimal(value).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
        writer.write_all(s.as_bytes())
    }
}
pub(crate) fn encode(value: &Value) -> Result<String, String> {
    let mut out = Vec::new();
    value
        .serialize(&mut Serializer::with_formatter(&mut out, ContractFormat))
        .map_err(|_| "ct_precision")?;
    String::from_utf8(out).map_err(|_| "ct_precision".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_decimal_paths_return_the_original_wage() {
        let wage = 18710699.487178538;
        assert_ne!(18710699487178538_u64 as f64 / 1e9, wage);
        for n in [
            wage,
            2171506583.882539,
            3965105.305188762,
            0.05,
            1e15,
            0.125,
            20_000_000.25,
        ] {
            let raw = encode(&Value::from(n)).unwrap();
            let (m, p) = raw.split_once("e-").unwrap();
            assert_eq!(
                m.parse::<u64>().unwrap() as f64 / 10f64.powi(p.parse().unwrap()),
                n
            );
            assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), Value::from(n));
        }
    }
    #[test]
    fn preserve_unknown_values_strings_integer_types_and_signed_zero() {
        let value =
            serde_json::json!({"X":"3.25","list":[null,0,0.0,-0.0,-200.2,2171506583.882539]});
        assert_eq!(
            serde_json::from_str::<Value>(&encode(&value).unwrap()).unwrap(),
            value
        );
        assert!(encode(&Value::from(1e-60)).is_err());
    }
}
