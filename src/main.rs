// SPDX-License-Identifier: LGPL-3.0-or-later
// Darkelf CLI — Copyright Dr. Kevin Moore and contributors.
#![forbid(unsafe_code)]
mod browser;
use anyhow::Result;
use clap::{Parser, ValueEnum};
use std::io::{self, Write};

#[derive(Clone, Copy, ValueEnum)]
enum ThemeName {
    Dark,
    Hacker,
    Light,
    Blue,
}
impl ThemeName {
    fn index(self) -> usize {
        match self {
            Self::Dark => 0,
            Self::Hacker => 1,
            Self::Light => 2,
            Self::Blue => 3,
        }
    }
}

#[derive(Parser)]
#[command(version, about = "Darkelf CLI Browser — native Rust")]
struct Args {
    #[arg(long)]
    browser: bool,
    /// Render the classic browser layout from local sample data without networking.
    #[arg(long)]
    preview_interface: bool,
    /// Select one of the original four themes.
    #[arg(long, value_enum, default_value = "blue")]
    theme: ThemeName,
    /// Test a neutral live search using ordinary HTTP(S).
    #[arg(long)]
    check_search: bool,
}

fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut input = String::new();
    if io::stdin().read_line(&mut input)? == 0 {
        anyhow::bail!("End of input");
    }
    Ok(input.trim().to_string())
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.preview_interface {
        return browser::preview_interface(args.theme.index());
    }
    let mut net = browser::Network::new();
    if args.check_search {
        return net.check_search();
    }
    if args.browser {
        return browser::Browser::new()
            .with_theme(args.theme.index())
            .run(&mut net);
    }
    println!("\n\x1b[1;36mDarkelf Main Menu\x1b[0m\n");
    loop {
        println!("\n[1] Browser\n[2] CLI Mode\n[Q] Quit\n");
        let choice = match prompt("Select: ") {
            Ok(s) => s,
            Err(_) => break,
        };
        match choice.to_ascii_lowercase().as_str() {
            "1" => {
                if let Err(error) = browser::Browser::new()
                    .with_theme(args.theme.index())
                    .run(&mut net)
                {
                    eprintln!("Browser: {error}");
                }
            }
            "2" => {
                if let Err(error) = browser::repl(&mut net) {
                    eprintln!("CLI: {error}");
                }
            }
            "q" => break,
            _ => println!("\x1b[31mInvalid option\x1b[0m"),
        }
    }
    Ok(())
}
