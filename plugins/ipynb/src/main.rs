mod animation;
mod ansi;
mod app;
mod cell;
mod charts;
mod collector;
mod document;
mod embedded;
mod env;
mod html;
mod kernel;
mod lang;
mod link;
mod markup;
mod measure;
mod model;
mod msg;
mod native;
mod nodes;
mod outputs;
mod page;
mod pyjson;
mod server;
mod session;
#[cfg(test)]
mod tests;
mod util;
mod variables;
mod view;
mod widget_view;
mod widgets;

fn main() {
    app::run();
}
