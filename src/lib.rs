mod support;
mod career_rules;
mod client;
mod communication;
mod economy;
mod archive;
mod fixtures;
mod bulk;
mod club;
mod contract_wire;
mod draft_favorites;
mod i18n;
mod performance;
mod protocol;
mod records;
mod roster;
mod roster_browse;
mod server;
mod staff;
mod signing_policy;

use mod_api_stable::{LogLevel, StableHost, StableMod};

fn init(host: &StableHost) -> StableMod {
    host.log(LogLevel::Info, "Game Editor registered the career client and server extensions.");
    let mut module = StableMod::new("game_editor");
    module.set_extension(client::EditorClient::default());
    module.set_server_extension(server::EditorServer::default());
    module
}

mod_api_stable::declare_stable_mod!(init, requires = 12);
