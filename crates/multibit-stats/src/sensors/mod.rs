//! Temperatures, battery and GPU readings.

mod battery;
mod gpu;

pub use battery::Battery;
pub use gpu::Gpu;

use serde::Serialize;
use sysinfo::Components;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Temperature {
    pub label: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Sensors {
    pub temperatures: Vec<Temperature>,
    pub battery: Option<Battery>,
    pub gpus: Vec<Gpu>,
}

/// Read every sensor now. Anything the machine does not have is simply absent.
pub fn read() -> Sensors {
    Sensors {
        temperatures: temperatures(),
        battery: battery::read(),
        gpus: gpu::read(),
    }
}

fn temperatures() -> Vec<Temperature> {
    let mut list: Vec<Temperature> = Components::new_with_refreshed_list()
        .iter()
        .filter_map(|c| {
            let celsius = c.temperature()?;
            celsius.is_finite().then(|| Temperature {
                label: c.label().to_owned(),
                celsius,
            })
        })
        .collect();
    list.sort_by(|a, b| a.label.cmp(&b.label));
    list
}
