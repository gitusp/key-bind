use std::env;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::ExitCode;

use key_bind::config::{self, LoadError};
use key_bind::macos;
use objc2::MainThreadMarker;

const USAGE: &str = "usage: key-bind [--help | --version]";

const EXAMPLE: &str = r#"[[rules]]
from = "ctrl+h"
to = "backspace"
except = ["com.apple.Terminal"]

[[rules]]
from = "escape"
to = "tab"

[[rules]]
from = "opt+left"
place = "left""#;

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => run(),
        [arg] if arg == "--help" => {
            println!("{}", help());
            ExitCode::SUCCESS
        }
        [arg] if arg == "--version" => {
            println!("key-bind {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [arg] | [_, arg, ..] => {
            eprintln!("key-bind: unexpected argument {arg:?}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn config_path() -> Option<PathBuf> {
    config::config_path(
        env::var_os("XDG_CONFIG_HOME").as_deref(),
        env::var_os("HOME").as_deref(),
    )
}

fn help() -> String {
    let path = config_path().map_or_else(
        || "unknown, because HOME is not set".to_owned(),
        |path| path.display().to_string(),
    );
    format!(
        "key-bind {version}
Remaps keys and places windows on macOS with rules from a TOML file.

{USAGE}

Config file: {path}
It is $XDG_CONFIG_HOME/key-bind/config.toml, or ~/.config/key-bind/config.toml
when XDG_CONFIG_HOME is not set. key-bind reloads the file on the next key press
after you save it.

Example:

{EXAMPLE}",
        version = env!("CARGO_PKG_VERSION"),
    )
}

fn run() -> ExitCode {
    let Some(path) = config_path() else {
        eprintln!("key-bind: cannot find the config file, because HOME is not set");
        return ExitCode::FAILURE;
    };
    let modified = config::modified(&path);
    let rules = match config::load(&path) {
        Ok(rules) => rules,
        Err(LoadError::Read(err)) if err.kind() == ErrorKind::NotFound => {
            eprintln!(
                "key-bind: no config file at {}\nCreate it with rules like these:\n\n{EXAMPLE}",
                path.display()
            );
            return ExitCode::FAILURE;
        }
        Err(err) => {
            eprintln!("key-bind: {}: {err}", path.display());
            return ExitCode::FAILURE;
        }
    };
    eprintln!(
        "loaded {} rule{} from {}",
        rules.len(),
        if rules.len() == 1 { "" } else { "s" },
        path.display()
    );
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    macos::run(mtm, path, modified, rules)
}
