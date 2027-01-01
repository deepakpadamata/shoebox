//! Argument parsing for `cargo xtask`.

use crate::corpus::Preset;
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub enum Command {
    Fixtures {
        preset: Preset,
        out: PathBuf,
        seed: u64,
        metadata_only: Option<bool>,
        realistic: bool,
    },
    Samples {
        out: PathBuf,
    },
    /// `keeper-fixture`: deterministic pre-created keeper library (root key, certs, 20 photos).
    KeeperFixture { out: PathBuf, seed: u64 },
    /// `faces`: generated face JPEGs, 10 identities x 20 photos, with labels.
    Faces { out: PathBuf, seed: u64 },
    /// `camera-roll`: seed manifest for iOS/Android camera rolls.
    CameraRoll { out: PathBuf, seed: u64 },
    /// `fixtures --preset takeout`: a synthetic Google Takeout in zip parts.
    Takeout {
        out: PathBuf,
        seed: u64,
    },
    /// `exports`: the checked-in Google Takeout and iCloud export fixtures.
    Exports {
        out: PathBuf,
    },
    Gazetteer {
        input: PathBuf,
        out: PathBuf,
    },
    Models {
        dir: PathBuf,
        check: bool,
    },
    Help,
}

pub const USAGE: &str = "\
usage:
  cargo xtask fixtures [--preset small|medium|large|takeout] [--out DIR] [--seed N]
                       [--metadata-only | --with-files]
      Generate a synthetic photo corpus (default: medium into fixtures-out/<preset>).
      `large` is metadata-only by default (manifest only, for benchmarks).
      `takeout` writes a Google Takeout in three zip parts with every quirk in
      docs/notes/takeout-format.md, and truth.json with what an import must make of it.
  cargo xtask samples [--out DIR]
      Regenerate the checked-in sample files (default: fixtures/samples).
  cargo xtask exports [--out DIR]
      Regenerate the checked-in export fixtures (default: fixtures/exports): a minimal,
      anonymised Google Takeout and iCloud Photos export with truth.json each.
  cargo xtask gazetteer [--in DIR] [--out FILE]
      Build the place list from GeoNames dumps downloaded by hand into DIR
      (default: fixtures-out/geonames) into FILE (default: crates/shoebox-search/data/places.bin).
  cargo xtask models [--dir DIR] [--check]
      Fetch the search models from pinned URLs into DIR (default: models), build the files Shoebox
      ships and write their hashes to crates/shoebox-search/src/models.rs. With --check, fail
      unless the built files match that file (release builds). Needs curl and uv.";

pub fn parse(args: &[String]) -> Result<Command, String> {
    let mut it = args.iter().map(String::as_str);
    match it.next() {
        None | Some("help" | "--help" | "-h") => Ok(Command::Help),
        Some("fixtures") => {
            let (mut preset, mut out, mut seed, mut meta, mut realistic) = (Preset::Medium, None, 1u64, None, false);
            let mut takeout = false;
            while let Some(flag) = it.next() {
                let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
                match flag {
                    "--preset" => {
                        let v = value("--preset")?;
                        if v == "takeout" {
                            takeout = true;
                        } else {
                            preset = Preset::parse(v).ok_or(format!("unknown preset `{v}`"))?;
                        }
                    }
                    "--out" => out = Some(PathBuf::from(value("--out")?)),
                    "--seed" => {
                        seed = value("--seed")?
                            .parse()
                            .map_err(|_| "--seed must be a number")?
                    }
                    "--metadata-only" => meta = Some(true),
                    "--with-files" => meta = Some(false),
                    "--realistic" => realistic = true,
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            if takeout {
                let out = out.unwrap_or_else(|| PathBuf::from("fixtures-out/takeout"));
                return Ok(Command::Takeout { out, seed });
            }
            let out = out.unwrap_or_else(|| PathBuf::from("fixtures-out").join(preset.name()));
            Ok(Command::Fixtures { preset, out, seed, metadata_only: meta, realistic })
        }
        Some("keeper-fixture") => {
            let mut out = PathBuf::from("fixtures-out/keeper-fixture");
            let mut seed = 1u64;
            while let Some(flag) = it.next() {
                match flag {
                    "--out" => out = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    "--seed" => seed = it.next().ok_or("--seed needs a value")?.parse().map_err(|_| "--seed must be a number")?,
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::KeeperFixture { out, seed })
        }
        Some("faces") => {
            let mut out = PathBuf::from("fixtures-out/faces");
            let mut seed = 1u64;
            while let Some(flag) = it.next() {
                match flag {
                    "--out" => out = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    "--seed" => seed = it.next().ok_or("--seed needs a value")?.parse().map_err(|_| "--seed must be a number")?,
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::Faces { out, seed })
        }
        Some("camera-roll") => {
            let mut out = PathBuf::from("fixtures-out/camera-roll");
            let mut seed = 1u64;
            while let Some(flag) = it.next() {
                match flag {
                    "--out" => out = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    "--seed" => seed = it.next().ok_or("--seed needs a value")?.parse().map_err(|_| "--seed must be a number")?,
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::CameraRoll { out, seed })
        }
        Some("samples") => {
            let mut out = PathBuf::from("fixtures/samples");
            while let Some(flag) = it.next() {
                match flag {
                    "--out" => out = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::Samples { out })
        }
        Some("exports") => {
            let mut out = PathBuf::from("fixtures/exports");
            while let Some(flag) = it.next() {
                match flag {
                    "--out" => out = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::Exports { out })
        }
        Some("gazetteer") => {
            let mut input = PathBuf::from("fixtures-out/geonames");
            let mut out = PathBuf::from("crates/shoebox-search/data/places.bin");
            while let Some(flag) = it.next() {
                match flag {
                    "--in" => input = PathBuf::from(it.next().ok_or("--in needs a value")?),
                    "--out" => out = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::Gazetteer { input, out })
        }
        Some("models") => {
            let (mut dir, mut check) = (PathBuf::from("models"), false);
            while let Some(flag) = it.next() {
                match flag {
                    "--dir" => dir = PathBuf::from(it.next().ok_or("--dir needs a value")?),
                    "--check" => check = true,
                    other => return Err(format!("unknown flag `{other}`")),
                }
            }
            Ok(Command::Models { dir, check })
        }
        Some(other) => Err(format!("unknown task `{other}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn fixtures_defaults_to_medium() {
        assert_eq!(
            parse(&args("fixtures")),
            Ok(Command::Fixtures {
                preset: Preset::Medium,
                out: PathBuf::from("fixtures-out/medium"),
                seed: 1,
                metadata_only: None,
                realistic: false
            })
        );
    }

    #[test]
    fn fixtures_flags() {
        assert_eq!(
            parse(&args(
                "fixtures --preset large --seed 9 --with-files --out /tmp/x"
            )),
            Ok(Command::Fixtures {
                preset: Preset::Large,
                out: PathBuf::from("/tmp/x"),
                seed: 9,
                metadata_only: Some(false),
                realistic: false
            })
        );
        assert!(matches!(
            parse(&args("fixtures --metadata-only")),
            Ok(Command::Fixtures {
                metadata_only: Some(true),
                ..
            })
        ));
    }

    #[test]
    fn samples_and_errors() {
        assert_eq!(
            parse(&args("samples")),
            Ok(Command::Samples {
                out: PathBuf::from("fixtures/samples")
            })
        );
        assert_eq!(parse(&[]), Ok(Command::Help));
        assert!(parse(&args("fixtures --preset huge")).is_err());
        assert!(parse(&args("fixtures --seed")).is_err());
        assert!(parse(&args("fixtures --bogus")).is_err());
        assert!(parse(&args("nope")).is_err());
    }
}
