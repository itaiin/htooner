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

    /// Consecutive same-shaped siblings needed before they become a table.
    #[arg(long, global = true)]
    pub min_rows: Option<usize>,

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
        if let Some(r) = self.min_rows {
            profile.min_rows = r;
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
