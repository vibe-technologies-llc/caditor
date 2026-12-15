use std::{ffi::OsString, path::PathBuf};

use caditor_file::MeshResolution;
use caditor_render::SurfaceSize;

use crate::{
    about,
    headless::{ConfigurationChoice, Conversion},
};

pub const SERVE_COMMAND: &str = "mcp";

#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    Run { open: Option<PathBuf> },
    Convert(Conversion),
    Serve(Serving),
    ConnectMcp { port: u16 },
    Version,
    Help,
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Serving {
    pub model: PathBuf,
    pub folders: Vec<PathBuf>,
}

impl Invocation {
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Self {
        let mut arguments = arguments.into_iter().peekable();

        if arguments
            .peek()
            .is_some_and(|first| first.as_os_str() == SERVE_COMMAND)
        {
            arguments.next();
            return Self::serving(arguments);
        }
        Self::opening(arguments)
    }

    fn serving(mut arguments: impl Iterator<Item = OsString>) -> Self {
        let mut models = Vec::new();
        let mut folders = Vec::new();
        let mut connect: Option<u16> = None;
        let mut options_ended = false;

        while let Some(argument) = arguments.next() {
            if options_ended {
                models.push(argument);
                continue;
            }
            match argument.to_str() {
                Some("--version" | "-V") => return Self::Version,
                Some("--help" | "-h") => return Self::Help,
                Some("--") => options_ended = true,
                Some("--connect") => match arguments
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .and_then(|text| text.parse::<u16>().ok())
                    .filter(|port| *port > 0)
                {
                    Some(port) => connect = Some(port),

                    None => {
                        return Self::Refused(
                            "--connect needs a loopback port number after it".to_owned(),
                        );
                    }
                },
                Some("--folder") => match arguments.next() {
                    Some(folder) => folders.push(PathBuf::from(folder)),
                    None => return Self::Refused(needs_a_value("--folder", "a folder")),
                },

                Some(option) if option.starts_with('-') && option.len() > 1 => {
                    return Self::Refused(format!(
                        "{} {SERVE_COMMAND} does not take {option}; run {} --help to see what it \
                         accepts",
                        about::NAME,
                        about::NAME
                    ));
                }

                _ => models.push(argument),
            }
        }

        if let Some(port) = connect {
            if !models.is_empty() || !folders.is_empty() {
                return Self::Refused(format!(
                    "{} {SERVE_COMMAND} --connect takes no model file or --folder",
                    about::NAME
                ));
            }

            return Self::ConnectMcp { port };
        }
        match <[OsString; 1]>::try_from(models) {
            Ok([model]) => Self::Serve(Serving {
                model: PathBuf::from(model),
                folders,
            }),
            Err(models) if models.is_empty() => Self::Refused(format!(
                "{} {SERVE_COMMAND} needs the .caditor model to work on",
                about::NAME
            )),
            Err(_) => Self::Refused(format!(
                "{} {SERVE_COMMAND} works on one model at a time; give it a single file",
                about::NAME
            )),
        }
    }

    fn opening(mut arguments: impl Iterator<Item = OsString>) -> Self {
        let mut paths = Vec::new();
        let mut options_ended = false;
        let mut output = None;
        let mut resolution = None;
        let mut size = None;
        let mut configuration = None;
        let mut every_configuration = false;

        while let Some(argument) = arguments.next() {
            if options_ended {
                paths.push(argument);
                continue;
            }
            match argument.to_str() {
                Some("--version" | "-V") => return Self::Version,
                Some("--help" | "-h") => return Self::Help,
                Some("--") => options_ended = true,
                Some("--export") => match arguments.next() {
                    Some(path) => output = Some(PathBuf::from(path)),
                    None => return Self::Refused(needs_a_value("--export", "an output file")),
                },

                Some("--resolution") => {
                    let chosen = arguments.next();
                    match chosen
                        .as_deref()
                        .and_then(|name| name.to_str())
                        .and_then(resolution_named)
                    {
                        Some(named) => resolution = Some(named),

                        None => {
                            return Self::Refused(
                                "--resolution takes coarse, standard or fine".to_owned(),
                            );
                        }
                    }
                }

                Some("--size") => {
                    let chosen = arguments.next();
                    match chosen
                        .as_deref()
                        .and_then(|name| name.to_str())
                        .and_then(size_named)
                    {
                        Some(named) => size = Some(named),

                        None => {
                            return Self::Refused(
                                "--size takes a width and a height in pixels, such as 1920x1080"
                                    .to_owned(),
                            );
                        }
                    }
                }

                Some("--configuration") => {
                    match arguments.next().and_then(|name| name.into_string().ok()) {
                        Some(name) if !name.trim().is_empty() => configuration = Some(name),

                        _ => {
                            return Self::Refused(needs_a_value(
                                "--configuration",
                                "the name of a configuration",
                            ));
                        }
                    }
                }

                Some("--all-configurations") => every_configuration = true,

                Some(option) if option.starts_with('-') && option.len() > 1 => {
                    return Self::Refused(format!(
                        "unknown option {option}; run {} --help to see what it accepts",
                        about::NAME
                    ));
                }

                _ => paths.push(argument),
            }
        }

        if paths.len() > 1 {
            return Self::Refused(format!(
                "{} opens one model at a time; give it a single file",
                about::NAME
            ));
        }

        let configurations = match (configuration, every_configuration) {
            (Some(_), true) => {
                return Self::Refused(
                    "--configuration and --all-configurations cannot be used together".to_owned(),
                );
            }

            (Some(name), false) => Some(ConfigurationChoice::Named(name)),
            (None, true) => Some(ConfigurationChoice::Every),
            (None, false) => None,
        };
        let model = paths.pop().map(PathBuf::from);
        match (output, model) {
            (Some(output), Some(model)) => Self::Convert(Conversion {
                model,
                output,
                resolution: resolution.unwrap_or_default(),
                size,
                configurations: configurations.unwrap_or_default(),
            }),
            (Some(_), None) => Self::Refused("--export needs the model to export".to_owned()),

            (None, _) if resolution.is_some() => {
                Self::Refused("--resolution only applies to --export".to_owned())
            }

            (None, _) if size.is_some() => {
                Self::Refused("--size only applies to --export".to_owned())
            }

            (None, _) if configurations == Some(ConfigurationChoice::Every) => {
                Self::Refused("--all-configurations only applies to --export".to_owned())
            }

            (None, _) if configurations.is_some() => {
                Self::Refused("--configuration only applies to --export".to_owned())
            }

            (None, open) => Self::Run { open },
        }
    }
}

fn needs_a_value(option: &str, what: &str) -> String {
    format!("{option} needs {what} after it")
}

fn resolution_named(name: &str) -> Option<MeshResolution> {
    MeshResolution::ALL
        .into_iter()
        .find(|resolution| resolution.name().eq_ignore_ascii_case(name))
}

fn size_named(text: &str) -> Option<SurfaceSize> {
    let (width, height) = text.split_once(['x', 'X', '×'])?;
    let side = |digits: &str| digits.parse::<u32>().ok().filter(|side| *side > 0);
    Some(SurfaceSize {
        width: side(width)?,
        height: side(height)?,
    })
}

pub fn usage() -> String {
    format!(
        "{}\nParametric CAD.\n\nUsage: {} [OPTIONS] [MODEL]\n\nArguments:\n  [MODEL]  \
         A .caditor model to open, or a .dxf or .step file to import\n\nOptions:\n  \
         --export <FILE>         Write MODEL's bodies, or those of a STEP file, to FILE (.stl, \
         .3mf, .obj, .glb, .step, .stp or .png) and exit, without opening a window; the status is 2 when a \
         feature failed\n  --resolution <NAME>     Mesh quality for STL and 3MF: \
         coarse, standard (the default) or fine\n  --size <WxH>            \
         Pixels of a .png export, 1920x1080 by default\n  --configuration <NAME>  \
         Export MODEL in that configuration instead of the active one\n  --all-configurations    \
         Export each configuration to its own file beside FILE, named after it\n  -h, --help              Show this help\n  -V, \
         --version           Show the version\n\nUsage: {} {SERVE_COMMAND} [--folder <DIR>]... \
         MODEL\n\nServes MODEL to an AI assistant over the Model Context Protocol on standard \
         input and output, without a window; a MODEL that does not exist yet starts empty.\n  \
         --folder <DIR>          Also let the assistant export into DIR, besides MODEL's own \
         folder\n",
        about::version_line(),
        about::NAME,
        about::NAME
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Invocation {
        Invocation::parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_start_empty() {
        assert_eq!(parse(&[]), Invocation::Run { open: None });
    }

    #[test]
    fn a_path_is_opened() {
        assert_eq!(
            parse(&["/home/someone/part.caditor"]),
            Invocation::Run {
                open: Some(PathBuf::from("/home/someone/part.caditor"))
            }
        );
    }

    #[test]
    fn version_and_help_win_over_paths() {
        assert_eq!(parse(&["part.caditor", "--version"]), Invocation::Version);
        assert_eq!(parse(&["-V"]), Invocation::Version);
        assert_eq!(parse(&["--help", "part.caditor"]), Invocation::Help);
        assert_eq!(parse(&["-h"]), Invocation::Help);
    }

    #[test]
    fn a_path_after_the_separator_may_look_like_an_option() {
        assert_eq!(
            parse(&["--", "-odd.caditor"]),
            Invocation::Run {
                open: Some(PathBuf::from("-odd.caditor"))
            }
        );
        assert_eq!(
            parse(&["--", "--version"]),
            Invocation::Run {
                open: Some(PathBuf::from("--version"))
            }
        );
    }

    #[test]
    fn a_lone_dash_is_a_path() {
        assert_eq!(
            parse(&["-"]),
            Invocation::Run {
                open: Some(PathBuf::from("-"))
            }
        );
    }

    #[test]
    fn unknown_options_and_several_paths_are_refused() {
        assert_eq!(
            parse(&["--frobnicate"]),
            Invocation::Refused(
                "unknown option --frobnicate; run caditor --help to see what it accepts".to_owned()
            )
        );
        assert!(matches!(
            parse(&["a.caditor", "b.caditor"]),
            Invocation::Refused(_)
        ));
    }

    #[test]
    fn export_names_the_output_and_the_model_and_takes_a_resolution() {
        assert_eq!(
            parse(&["--export", "out.step", "part.caditor"]),
            Invocation::Convert(Conversion {
                model: PathBuf::from("part.caditor"),
                output: PathBuf::from("out.step"),
                resolution: MeshResolution::Standard,
                size: None,
                configurations: ConfigurationChoice::Active,
            })
        );
        assert_eq!(
            parse(&[
                "part.caditor",
                "--resolution",
                "Fine",
                "--export",
                "out.stl"
            ]),
            Invocation::Convert(Conversion {
                model: PathBuf::from("part.caditor"),
                output: PathBuf::from("out.stl"),
                resolution: MeshResolution::Fine,
                size: None,
                configurations: ConfigurationChoice::Active,
            })
        );
    }

    #[test]
    fn export_takes_the_size_of_an_image() {
        assert_eq!(
            parse(&["--export", "view.png", "--size", "800x600", "part.caditor"]),
            Invocation::Convert(Conversion {
                model: PathBuf::from("part.caditor"),
                output: PathBuf::from("view.png"),
                resolution: MeshResolution::Standard,
                size: Some(SurfaceSize {
                    width: 800,
                    height: 600,
                }),
                configurations: ConfigurationChoice::Active,
            })
        );
        assert_eq!(
            size_named("640X480"),
            Some(SurfaceSize {
                width: 640,
                height: 480,
            })
        );
        assert_eq!(size_named("0x480"), None);
        assert_eq!(size_named("wide"), None);
        assert_eq!(size_named("640x"), None);
    }

    #[test]
    fn export_takes_one_configuration_or_every_one() {
        let chosen = |arguments: &[&str]| match parse(arguments) {
            Invocation::Convert(conversion) => conversion.configurations,
            other => panic!("{other:?}"),
        };

        assert_eq!(
            chosen(&["--export", "o.stl", "--configuration", "M8", "p.caditor"]),
            ConfigurationChoice::Named("M8".to_owned())
        );
        assert_eq!(
            chosen(&["--all-configurations", "--export", "o.stl", "p.caditor"]),
            ConfigurationChoice::Every
        );
        assert_eq!(
            chosen(&["--export", "o.stl", "p.caditor"]),
            ConfigurationChoice::Active
        );
    }

    #[test]
    fn export_without_what_it_needs_is_refused_in_words() {
        let refused = |arguments: &[&str]| match parse(arguments) {
            Invocation::Refused(reason) => reason,
            other => panic!("{other:?}"),
        };

        assert_eq!(
            refused(&["part.caditor", "--export"]),
            "--export needs an output file after it"
        );
        assert_eq!(
            refused(&["--export", "out.step"]),
            "--export needs the model to export"
        );
        assert_eq!(
            refused(&["--resolution", "huge", "--export", "o.stl", "p.caditor"]),
            "--resolution takes coarse, standard or fine"
        );
        assert_eq!(
            refused(&["--resolution", "fine", "part.caditor"]),
            "--resolution only applies to --export"
        );
        assert_eq!(
            refused(&["--size", "800x600", "part.caditor"]),
            "--size only applies to --export"
        );
        assert_eq!(
            refused(&["--size", "big", "--export", "o.png", "p.caditor"]),
            "--size takes a width and a height in pixels, such as 1920x1080"
        );
        assert_eq!(
            refused(&["--export", "o.stl", "p.caditor", "--configuration"]),
            "--configuration needs the name of a configuration after it"
        );
        assert_eq!(
            refused(&[
                "--configuration",
                "M4",
                "--all-configurations",
                "--export",
                "o.stl",
                "p.caditor"
            ]),
            "--configuration and --all-configurations cannot be used together"
        );
        assert_eq!(
            refused(&["--configuration", "M4", "part.caditor"]),
            "--configuration only applies to --export"
        );
        assert_eq!(
            refused(&["--all-configurations", "part.caditor"]),
            "--all-configurations only applies to --export"
        );
    }

    #[test]
    fn mcp_serves_one_model_and_takes_folders() {
        assert_eq!(
            parse(&[
                "mcp",
                "--folder",
                "/tmp/out",
                "part.caditor",
                "--folder",
                "exports"
            ]),
            Invocation::Serve(Serving {
                model: PathBuf::from("part.caditor"),
                folders: vec![PathBuf::from("/tmp/out"), PathBuf::from("exports")],
            })
        );
        assert_eq!(
            parse(&["mcp", "--", "--odd.caditor"]),
            Invocation::Serve(Serving {
                model: PathBuf::from("--odd.caditor"),
                folders: Vec::new(),
            })
        );
        assert_eq!(
            parse(&["./mcp"]),
            Invocation::Run {
                open: Some(PathBuf::from("./mcp"))
            }
        );
        assert_eq!(parse(&["mcp", "--help"]), Invocation::Help);
    }

    #[test]
    fn mcp_without_one_model_is_refused_in_words() {
        let refused = |arguments: &[&str]| match parse(arguments) {
            Invocation::Refused(reason) => reason,
            other => panic!("{other:?}"),
        };

        assert_eq!(
            refused(&["mcp"]),
            "caditor mcp needs the .caditor model to work on"
        );
        assert_eq!(
            refused(&["mcp", "a.caditor", "b.caditor"]),
            "caditor mcp works on one model at a time; give it a single file"
        );
        assert_eq!(
            refused(&["mcp", "a.caditor", "--folder"]),
            "--folder needs a folder after it"
        );
        assert_eq!(
            refused(&["mcp", "--export", "o.stl", "a.caditor"]),
            "caditor mcp does not take --export; run caditor --help to see what it accepts"
        );
        assert_eq!(
            parse(&["mcp", "--connect", "45123"]),
            Invocation::ConnectMcp { port: 45123 }
        );
        assert_eq!(
            refused(&["mcp", "--connect", "0"]),
            "--connect needs a loopback port number after it"
        );
        assert_eq!(
            refused(&["mcp", "--connect", "45123", "a.caditor"]),
            "caditor mcp --connect takes no model file or --folder"
        );
    }

    #[test]
    fn usage_names_the_version() {
        assert!(usage().starts_with(&about::version_line()));
    }
}
