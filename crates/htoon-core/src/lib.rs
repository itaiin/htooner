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
    // Wrapper merging deliberately comes *after* tabularization; see
    // `collapse::merge_wrapper_chains` for why the order matters.
    collapse::inline_markdown(&mut dom, &opts.profile);
    tabularize::tabularize(&mut dom, &opts.profile);
    collapse::merge_wrapper_chains(&mut dom, &opts.profile);

    // These follow from the fidelity mode rather than being independent knobs;
    // deriving them here keeps them from disagreeing with the profile.
    let mut emit_opts = opts.emit.clone();
    if opts.profile.lossless {
        emit_opts.keep_frame = true;
        // `§N` is a navigation aid for reading, not part of the decodable
        // syntax; leaving it on would corrupt the round-trip.
        emit_opts.anchors = emit::Anchors::None;
    }
    emit::emit(&dom, &emit_opts)
}
