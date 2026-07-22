mod commands;
mod control;
mod repository;

use commands::Command;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let command = Command::parse(std::env::args().skip(1).collect())?;
    commands::run(command)
}
