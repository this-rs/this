//! Input to an authenticated native host. Neither references, thresholds
//! nor executable capabilities are accepted across this boundary.
use super::*;
use serde::Deserialize;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub object: String,
    pub version: u64,
    pub context: String,
    pub stream: String,
    pub epoch: u64,
    pub capture: u64,
    pub tick: u64,
    pub hz: u64,
    pub input: Value,
    pub readings: BTreeMap<String, i64>,
}

#[derive(Deserialize, Serialize)]
struct Payload {
    input: Value,
    readings: BTreeMap<String, i64>,
}

impl Monitor {
    /// The caller pins a schema to a producer version and supplies its grant.
    /// An absent channel is refused at acquisition, never interpreted as zero.
    pub fn register_channel(
        &mut self,
        spec: Instrument,
        access: Capability,
        channel: String,
    ) -> Result<(), String> {
        if !valid(&channel) || !spec.input_ports.is_empty() || spec.parameter != [0, 0] {
            return Err("invalid scalar channel contract".into());
        }
        let mut spec = spec;
        spec.operator = format!("{} / readings[{channel}]", spec.operator);
        self.register_typed(spec, access, move |payload: Payload, _, _| {
            payload
                .readings
                .get(&channel)
                .copied()
                .ok_or("missing frame channel".into())
        })
    }

    /// Keep the native identity and timebase. Input and recorded codes enter
    /// the digest, independently supplied reference values do not.
    pub fn publish_frame(&mut self, schema: String, f: Frame) -> Result<Key, String> {
        if !f.input.is_object() || f.readings.len() > 64 || !f.readings.keys().all(|n| valid(n)) {
            return Err("invalid capture frame".into());
        }
        let object = Key {
            id: f.object,
            version: f.version,
        };
        let stamp = Stamp {
            object: object.clone(),
            context: f.context,
            stream: f.stream,
            epoch: f.epoch,
            capture: f.capture,
            tick: f.tick,
            hz: f.hz,
        };
        self.publish(
            stamp,
            schema,
            json!(Payload {
                input: f.input,
                readings: f.readings
            }),
        )?;
        Ok(object)
    }
}
