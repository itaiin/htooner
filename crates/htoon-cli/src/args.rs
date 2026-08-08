//! CLI surface and its translation into core options.

use clap::{Parser, Subcommand, ValueEnum};
use htoon_core::ConvertOpts;
use htoon_core::emit::{Anchors, EmitOpts};
use htoon_core::profile::Profile;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum AnchorMode {
    None,
    Landmarks,
    All,
}

impl From<AnchorMode> for Anchors {
    fn from(m: AnchorMode) -> Self {
        match m {
            AnchorMode::None => Anchors::None,
            AnchorMode::Landmarks => Anchors::Landmarks,
            AnchorMode::All => Anchors::All,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "htoon",
    version,
    about = "Transcode HTML into a token-efficient dialect for LLM agents"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,

    /// Pruning aggressiveness.
    #[arg(long, global = true, default_value = "balanced")]
    pub profile: String,

    /// Keep every element and attribute, and emit output `htoon decode` can
    /// turn back into HTML.
    #[arg(long, global = true)]
    pub lossless: bool,

    /// Source-line markers. Defaults to `landmarks` for files, `none` for URLs.
    #[arg(long, global = true, value_enum)]
    pub anchors: Option<AnchorMode>,

    /// Truncate text nodes longer than this many characters.
    #[arg(long, global = true)]
    pub max_text: Option<usize>,

    /// Truncate attribute values longer than this many characters. Some links
    /// embed a whole document; data URIs are unbounded.
    #[arg(long, global = true)]
    pub max_attr: Option<usize>,

    /// Consecutive same-shaped siblings needed before they become a table.
    #[arg(long, global = true)]
    pub min_rows: Option<usize>,

    /// How completely the smaller of two siblings' field sets must sit inside
    /// the larger for them to tabularize together, in 0.0..=1.0. This measures
    /// containment, so even 1.0 still groups a row that merely omits optional
    /// fields; lower values additionally tolerate rows with unexpected ones.
    #[arg(long, global = true)]
    pub shape_similarity: Option<f64>,

    /// Cap on columns in one tabular row.
    #[arg(long, global = true)]
    pub max_slots: Option<usize>,

    /// Omit the format legend header.
    #[arg(long, global = true)]
    pub no_legend: bool,
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Convert a local HTML file.
    Convert { path: String },
    /// Fetch a URL and convert it.
    Fetch {
        url: String,
        #[arg(long, default_value_t = 20)]
        timeout: u64,
    },
    /// Decode lossless htoon back into HTML.
    Decode { path: String },
    /// Report token counts before and after conversion.
    Stats { path: String },
    /// Report savings across every fixture in the corpus.
    Bench {
        #[arg(long, default_value = "corpus")]
        dir: String,
        /// Fetch and measure the real pages in `corpus/live-pages.json`
        /// instead of the local fixtures. Requires network access.
        #[arg(long)]
        live: bool,
    },
    /// Handle a Claude Code PostToolUse payload on stdin.
    Hook {
        /// Print the settings.json snippet instead of handling a payload.
        #[arg(long)]
        install: bool,
    },
    /// Run the MCP server over stdio.
    Mcp,
}

impl Cli {
    /// Builds core options, defaulting anchors according to the subcommand.
    pub fn build_opts(&self) -> Result<ConvertOpts, String> {
        let mut profile = if self.lossless {
            Profile::lossless()
        } else {
            Profile::from_name(&self.profile)
                .ok_or_else(|| format!("unknown profile: {}", self.profile))?
        };
        if let Some(m) = self.max_text {
            profile.max_text = m;
        }
        if let Some(m) = self.max_attr {
            profile.max_attr = m;
        }
        if let Some(r) = self.min_rows {
            profile.min_rows = r;
        }
        if let Some(s) = self.shape_similarity {
            if !(0.0..=1.0).contains(&s) {
                return Err(format!("--shape-similarity must be in 0.0..=1.0, got {s}"));
            }
            profile.shape_similarity = s;
        }
        if let Some(m) = self.max_slots {
            profile.max_slots = m;
        }

        let default_anchors = match self.cmd {
            // Nothing fetched over HTTP can be edited in place, so line
            // markers would only cost tokens.
            Cmd::Fetch { .. } => Anchors::None,
            _ => Anchors::Landmarks,
        };
        let anchors = self.anchors.map(Into::into).unwrap_or(default_anchors);

        Ok(ConvertOpts {
            profile,
            emit: EmitOpts {
                anchors,
                legend: !self.no_legend,
                indent: 2,
                // `convert` turns this on for the lossless profile.
                keep_frame: false,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn cli(args: &[&str]) -> Cli {
        let mut full = vec!["htoon"];
        full.extend_from_slice(args);
        Cli::try_parse_from(full).expect("parse")
    }

    #[test]
    fn defaults_to_the_balanced_profile() {
        let opts = cli(&["convert", "x.html"]).build_opts().unwrap();
        assert!(!opts.profile.lossless);
        assert!(opts.profile.collapse_wrappers);
        assert_eq!(opts.profile.keep_classes, 2);
    }

    #[test]
    fn lossless_flag_overrides_the_named_profile() {
        let opts = cli(&["convert", "--lossless", "--profile", "aggressive", "x.html"])
            .build_opts()
            .unwrap();
        assert!(opts.profile.lossless);
        assert!(!opts.profile.collapse_wrappers);
    }

    #[test]
    fn unknown_profile_is_rejected() {
        let err = cli(&["convert", "--profile", "nope", "x.html"])
            .build_opts()
            .unwrap_err();
        assert!(err.contains("unknown profile"), "got {err}");
    }

    #[test]
    fn fetch_defaults_to_no_anchors_and_files_to_landmarks() {
        // Nothing fetched over HTTP can be edited, so line markers would only
        // cost tokens; a local file is worth annotating.
        let fetched = cli(&["fetch", "https://x/"]).build_opts().unwrap();
        assert_eq!(fetched.emit.anchors, Anchors::None);
        let local = cli(&["convert", "x.html"]).build_opts().unwrap();
        assert_eq!(local.emit.anchors, Anchors::Landmarks);
    }

    #[test]
    fn explicit_anchor_mode_beats_the_per_command_default() {
        let opts = cli(&["fetch", "--anchors", "all", "https://x/"])
            .build_opts()
            .unwrap();
        assert_eq!(opts.emit.anchors, Anchors::All);
    }

    #[test]
    fn tuning_flags_reach_the_profile() {
        let opts = cli(&[
            "convert",
            "--max-text",
            "50",
            "--min-rows",
            "7",
            "--max-slots",
            "9",
            "--shape-similarity",
            "0.25",
            "x.html",
        ])
        .build_opts()
        .unwrap();
        assert_eq!(opts.profile.max_text, 50);
        assert_eq!(opts.profile.min_rows, 7);
        assert_eq!(opts.profile.max_slots, 9);
        assert!((opts.profile.shape_similarity - 0.25).abs() < f64::EPSILON);
    }

    #[test]
    fn out_of_range_similarity_is_rejected() {
        // `=` form, so clap does not read a negative value as a flag.
        for bad in ["--shape-similarity=-0.1", "--shape-similarity=1.5"] {
            let err = cli(&["convert", bad, "x.html"]).build_opts().unwrap_err();
            assert!(err.contains("shape-similarity"), "got {err}");
        }
    }

    #[test]
    fn boundary_similarity_values_are_accepted() {
        for ok in ["--shape-similarity=0.0", "--shape-similarity=1.0"] {
            assert!(cli(&["convert", ok, "x.html"]).build_opts().is_ok());
        }
    }

    #[test]
    fn no_legend_suppresses_the_header() {
        assert!(
            !cli(&["convert", "--no-legend", "x.html"])
                .build_opts()
                .unwrap()
                .emit
                .legend
        );
        assert!(
            cli(&["convert", "x.html"])
                .build_opts()
                .unwrap()
                .emit
                .legend
        );
    }
}
