//! GPUI frontend for Oma Bible.

mod actions;
mod app;
mod chrome;
mod explore;
mod marker;
mod plans;
mod reader;
mod rtl;
mod study_split;
mod theme;
mod tools;
mod words;

use app::run;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
