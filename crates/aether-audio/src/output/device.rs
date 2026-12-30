use aether_domain::{DeviceId, OutputDevice};
use cpal::traits::{DeviceTrait, HostTrait};

pub fn list_output_devices() -> Vec<OutputDevice> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());

    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for dev in devices {
        let Ok(id) = dev.id() else {
            continue;
        };
        let id_str = id.to_string();
        let name = dev
            .description()
            .map(|d| d.name().to_string())
            .unwrap_or_else(|_| id_str.clone());
        let is_default = default_id.as_deref() == Some(id_str.as_str());
        out.push(OutputDevice {
            id: DeviceId(id_str),
            name,
            is_default,
        });
    }
    out
}
