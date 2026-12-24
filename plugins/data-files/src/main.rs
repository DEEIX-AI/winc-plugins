mod branch;
mod infer;
mod ini;
mod open;
mod outline;
mod page;
mod read;
mod value;
mod write;
mod xml;

use winc_plugin::Messages;

fn main() {
    let messages = Messages::new(
        &[
            ("en-US", include_str!("../locales/en-US.json")),
            ("zh-CN", include_str!("../locales/zh-CN.json")),
        ],
        |_| "failed",
    );
    winc_plugin::serve(messages, page::Plugin::default());
}
