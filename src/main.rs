use std::env;
use std::ffi::OsString;
use std::process::ExitCode;

use objc2::MainThreadMarker;
use place::macos;
use place::place::Place;

const USAGE: &str = "\
usage: place <left|right|top|bottom|fill>
       place --help
       place --version";

#[derive(Debug, PartialEq)]
enum Command {
    Place(Place),
    Help,
    Version,
}

fn parse(args: &[OsString]) -> Option<Command> {
    let [arg] = args else {
        return None;
    };
    let command = match arg.to_str()? {
        "left" => Command::Place(Place::Left),
        "right" => Command::Place(Place::Right),
        "top" => Command::Place(Place::Top),
        "bottom" => Command::Place(Place::Bottom),
        "fill" => Command::Place(Place::Fill),
        "--help" => Command::Help,
        "--version" => Command::Version,
        _ => return None,
    };
    Some(command)
}

fn help() -> String {
    format!(
        "place {version}
Moves the focused window of the frontmost app, then exits.

{USAGE}

Places:
  left    the left half of the screen
  right   the right half of the screen
  top     the top half of the screen
  bottom  the bottom half of the screen
  fill    the whole screen

The screen is the one that holds the center of the window. The window does not
cover the menu bar or the Dock. The app that runs this command needs
Accessibility permission.

Exit status: 0 after the window moves, 1 when it cannot move, and 2 for a
missing, unknown, or extra argument.",
        version = env!("CARGO_PKG_VERSION"),
    )
}

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    match parse(&args) {
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Some(Command::Help) => {
            println!("{}", help());
            ExitCode::SUCCESS
        }
        Some(Command::Version) => {
            println!("place {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Command::Place(place)) => {
            let mtm = MainThreadMarker::new().expect("main runs on the main thread");
            match macos::place_focused_window(mtm, place) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("place: {err}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    fn parse_strs(args: &[&str]) -> Option<Command> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args)
    }

    #[test]
    fn each_place_name_parses_to_its_place() {
        assert_eq!(parse_strs(&["left"]), Some(Command::Place(Place::Left)));
        assert_eq!(parse_strs(&["right"]), Some(Command::Place(Place::Right)));
        assert_eq!(parse_strs(&["top"]), Some(Command::Place(Place::Top)));
        assert_eq!(parse_strs(&["bottom"]), Some(Command::Place(Place::Bottom)));
        assert_eq!(parse_strs(&["fill"]), Some(Command::Place(Place::Fill)));
    }

    #[test]
    fn help_and_version_parse_alone() {
        assert_eq!(parse_strs(&["--help"]), Some(Command::Help));
        assert_eq!(parse_strs(&["--version"]), Some(Command::Version));
    }

    #[test]
    fn a_missing_argument_is_a_usage_error() {
        assert_eq!(parse_strs(&[]), None);
    }

    #[test]
    fn an_unknown_argument_is_a_usage_error() {
        for arg in ["lft", "Left", "LEFT", " left", "-h", "help", "--left", ""] {
            assert_eq!(parse_strs(&[arg]), None, "{arg:?}");
        }
        assert_eq!(parse(&[OsString::from_vec(b"left\xff".to_vec())]), None);
    }

    #[test]
    fn an_extra_argument_is_a_usage_error() {
        for args in [
            &["left", "right"][..],
            &["left", "left"],
            &["left", "--help"],
            &["--help", "left"],
            &["--version", "--help"],
        ] {
            assert_eq!(parse_strs(args), None, "{args:?}");
        }
    }
}
