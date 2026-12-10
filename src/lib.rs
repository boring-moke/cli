pub mod cli;
pub mod config;
pub mod mcp;
pub mod media;

pub fn main_entry() -> i32 {
    cli::run(std::env::args_os())
}
