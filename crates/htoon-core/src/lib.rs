//! Transcodes HTML into a dense, LLM-legible dialect: an indented Pug-like
//! skeleton with TOON tabular blocks wherever sibling repetition is detected.
//!
//! The pipeline is a sequence of independent passes over a flat arena IR:
//!
//! ```text
//! parse → prune → collapse → tabularize → emit
//! ```

pub mod collapse;
pub mod decode;
pub mod dom;
pub mod emit;
pub mod parse;
pub mod profile;
pub mod prune;
pub mod shape;
pub mod tabularize;
pub mod tags;
pub mod toon;

use emit::EmitOpts;
use profile::Profile;

#[derive(Debug, Clone, Default)]
pub struct ConvertOpts {
    pub profile: Profile,
    pub emit: EmitOpts,
}

/// Runs the whole pipeline over a document.
pub fn convert(html: &str, opts: &ConvertOpts) -> String {
    let mut dom = parse::parse_html(html);
    prune::prune(&mut dom, &opts.profile);
    collapse::collapse(&mut dom, &opts.profile);
    tabularize::tabularize(&mut dom, &opts.profile);

    // Frame retention is a consequence of the fidelity mode, not an
    // independent knob; deriving it here keeps the two from disagreeing.
    let mut emit_opts = opts.emit.clone();
    emit_opts.keep_frame |= opts.profile.lossless;
    emit::emit(&dom, &emit_opts)
}
