pub mod auth;
pub mod cli;
pub mod config;
pub mod mcp;
pub mod media;
pub mod models;
pub mod paths;
pub mod setup;
pub mod store;

pub fn main_entry() -> i32 {
    cli::run(std::env::args_os())
}
