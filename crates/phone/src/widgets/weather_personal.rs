//! Widget group "weather and personal": `weather`, `forecast`, `sun`, `air`, `moon`, `note`,
//! `checklist`, `counter`, `pet`, `breathe`, `quote`, `label`, `battery`, `phoneapps`, `pcswitch`,
//! `photos`. Catalogue: `crates/protocol/catalogue/weather-personal.json`; agent feeds:
//! `crates/agent/src/providers/weather_personal.rs`.

#[path = "weather_personal/astro.rs"]
pub mod astro;
#[path = "weather_personal/detail.rs"]
pub mod detail;
#[path = "weather_personal/device.rs"]
mod device;
#[path = "weather_personal/icons.rs"]
pub mod icons;
#[path = "weather_personal/personal.rs"]
mod personal;
#[path = "weather_personal/pet.rs"]
mod pet;
#[path = "weather_personal/phoneapps.rs"]
pub mod phoneapps;
#[path = "weather_personal/photos.rs"]
mod photos;
#[path = "weather_personal/sky.rs"]
mod sky;
#[path = "weather_personal/textinput.rs"]
pub mod textinput;
#[path = "weather_personal/util.rs"]
mod util;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    sky::register(reg);
    personal::register(reg);
    device::register(reg);
    pet::register(reg);
    phoneapps::register(reg);
    photos::register(reg);
}
