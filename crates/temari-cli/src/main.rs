use clap::Parser;

#[derive(Parser)]
#[command(name = "temari", version, about = "Organize files from the terminal")]
struct Cli {}

fn main() {
    Cli::parse();
}
