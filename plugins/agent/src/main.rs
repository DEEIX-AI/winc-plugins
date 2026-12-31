mod acp;
mod actions;
mod agents;
mod ask;
mod attach;
mod background;
mod chats;
mod confirm;
mod context;
mod diffstat;
mod files;
mod folder_server;
mod history;
mod icons;
mod mcp;
mod page;
mod permission;
mod picker;
mod pictures;
mod plugin;
mod remote;
mod review;
mod session;
mod slash;
mod state;
mod store;
mod subagents;
mod terminals;
mod text;
mod winc;

use winc_plugin::{Fault, Messages};

fn fault_key(fault: Fault) -> &'static str {
    match fault {
        Fault::Method => text::FAULT_METHOD,
        Fault::Cancelled => text::FAULT_CANCELLED,
        _ => text::FAULT_FAILED,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(folder_server::PROXY) {
        if let Err(error) = folder_server::proxy() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(unix)]
    if args.get(1).map(String::as_str) == Some(acp::GUARD) {
        acp::guard(&args[2..]);
        return;
    }
    let messages = Messages::new(
        &[
            ("en-US", include_str!("../locales/en-US.json")),
            ("zh-CN", include_str!("../locales/zh-CN.json")),
        ],
        fault_key,
    );
    winc_plugin::serve(messages, plugin::Agent::default());
}
