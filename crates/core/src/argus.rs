//! What Argus, a task manager, tells about the computer when its AI access is switched on.
//! It measures what we do not: temperatures, power, the graphics card.
use serde_json::{json, Value};

/// The versions of its protocol worth trying, the one of 0.9.2 first. The overview has not changed between them.
pub const PROTOCOLS: std::ops::RangeInclusive<u32> = 2..=9;
/// Readings older than this say nothing about now.
const STALE: f64 = 30.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// 0–1.
    pub load: f32,
    /// Bytes of its own memory.
    pub used: u64,
    pub total: u64,
    pub celsius: Option<f32>,
    pub watts: Option<f32>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub model: String,
    /// How much of the time it is busy, 0–1.
    pub active: Option<f32>,
    pub celsius: Option<f32>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub cpu_celsius: Option<f32>,
    pub cpu_watts: Option<f32>,
    /// It slows itself down because of the heat.
    pub throttling: bool,
    pub gpus: Vec<Gpu>,
    pub drives: Vec<Drive>,
}
impl Readings {
    /// The card that works the hardest; of idle ones the one with the most memory.
    pub fn gpu(&self) -> Option<&Gpu> {
        self.gpus.iter().max_by(|a, b| a.load.total_cmp(&b.load).then(a.total.cmp(&b.total)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Readings(Readings),
    /// It speaks another version.
    Protocol,
    Nothing,
}

pub fn request(protocol: u32) -> Vec<u8> {
    json!({ "protocol": protocol, "query": { "kind": "overview" } }).to_string().into_bytes()
}

pub fn parse(bytes: &[u8]) -> Reply {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return Reply::Nothing };
    if v["refused"]["reason"] == "protocol" {
        return Reply::Protocol;
    }
    let a = &v["answer"];
    if !a.is_object() || a["sampleAgeSeconds"].as_f64().is_none_or(|s| s > STALE) {
        return Reply::Nothing;
    }
    let num = |v: &Value| v.as_f64().filter(|n| *n >= 0.0).map(|n| n as f32);
    let share = |v: &Value| num(v).map(|n| (n / 100.0).min(1.0));
    // A sensor that is not there reads as nothing or as zero.
    let positive = |v: &Value| num(v).filter(|n| *n > 0.0);
    let text = |v: &Value| v.as_str().unwrap_or("").trim().chars().take(60).collect::<String>();
    let mib = |v: &Value| (num(v).unwrap_or(0.0) as f64 * 1048576.0) as u64;
    let list = |v: &Value| v.as_array().map(|l| l.iter().take(8).cloned().collect::<Vec<_>>()).unwrap_or_default();
    Reply::Readings(Readings {
        cpu_celsius: positive(&a["cpu"]["packageCelsius"]),
        cpu_watts: positive(&a["cpu"]["packageWatts"]),
        throttling: a["cpu"]["thermalThrottling"] == true,
        gpus: list(&a["gpus"])
            .iter()
            .map(|g| Gpu {
                name: text(&g["name"]),
                load: share(&g["usagePercent"]).unwrap_or(0.0),
                used: mib(&g["dedicatedUsedMiB"]),
                total: mib(&g["dedicatedTotalMiB"]),
                celsius: positive(&g["celsius"]),
                watts: positive(&g["watts"]),
            })
            .collect(),
        drives: list(&a["disks"]).iter().map(|d| Drive { model: text(&d["model"]), active: share(&d["activePercent"]), celsius: positive(&d["celsius"]) }).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overview_is_read_and_what_is_missing_stays_unknown() {
        let v = json!({ "answer": {
            "sampleAgeSeconds": 0.8,
            "cpu": { "packageCelsius": 54.5, "packageWatts": null, "thermalThrottling": null },
            "gpus": [
                { "name": "Built in", "usagePercent": 3.0, "dedicatedUsedMiB": 100, "dedicatedTotalMiB": 512, "celsius": null, "watts": 0 },
                { "name": "Big one", "usagePercent": 41.0, "dedicatedUsedMiB": 2048, "dedicatedTotalMiB": 8192, "celsius": 61.0, "watts": 120.4 }
            ],
            "disks": [{ "model": "SSD", "activePercent": 12.0, "celsius": 40.0 }]
        }});
        let Reply::Readings(r) = parse(v.to_string().as_bytes()) else { panic!() };
        assert_eq!((r.cpu_celsius, r.cpu_watts, r.throttling), (Some(54.5), None, false));
        let g = r.gpu().unwrap();
        assert_eq!((g.name.as_str(), g.load, g.used, g.total, g.celsius), ("Big one", 0.41, 2 << 30, 8 << 30, Some(61.0)));
        assert_eq!(r.gpus[0].watts, None);
        assert_eq!(r.drives, [Drive { model: "SSD".into(), active: Some(0.12), celsius: Some(40.0) }]);
    }
    #[test]
    fn refusals_old_readings_and_nonsense_are_no_readings() {
        assert_eq!(parse(br#"{"refused":{"reason":"protocol","message":"This Argus speaks protocol 2"}}"#), Reply::Protocol);
        assert_eq!(parse(br#"{"refused":{"reason":"unavailable","message":"no sample yet"}}"#), Reply::Nothing);
        assert_eq!(parse(br#"{"answer":{"sampleAgeSeconds":90,"cpu":{}}}"#), Reply::Nothing);
        for b in [&b""[..], b"[]", b"{", b"{\"answer\":5}", &[0xff; 9]] {
            assert_eq!(parse(b), Reply::Nothing);
        }
        assert_eq!(parse(br#"{"answer":{"sampleAgeSeconds":1,"gpus":7,"disks":[3]}}"#), Reply::Readings(Readings { drives: vec![Drive::default()], ..Default::default() }));
    }
}
