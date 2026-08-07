mod args;
mod fetch;
mod hook;
mod sniff;

use std::process::ExitCode;

use clap::Parser;
use htoon_core::convert;

use args::{Cli, Cmd};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("htoon: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<String, String> {
    // The hook is handled before anything fallible: it must exit 0 and emit a
    // pass-through response no matter what, including on bad flags.
    if let Cmd::Hook { install } = &cli.cmd {
        if *install {
            return Ok(format!("{}\n", hook::INSTALL_SNIPPET));
        }
        let mut payload = String::new();
        if std::io::Read::read_to_string(&mut std::io::stdin(), &mut payload).is_err() {
            return Ok("{}".to_string());
        }
        return Ok(hook::handle(&payload));
    }

    let opts = cli.build_opts()?;
    match &cli.cmd {
        Cmd::Convert { path } => {
            let html = read_file(path)?;
            Ok(convert(&html, &opts))
        }
        Cmd::Stats { path } => {
            let html = read_file(path)?;
            let out = convert(&html, &opts);
            Ok(stats_line(&html, &out))
        }
        Cmd::Fetch { url, timeout } => {
            let got = fetch::fetch_html(url, *timeout)?;
            // Non-markup responses are returned untouched; converting JSON or
            // plain text would only corrupt it.
            if got.is_html {
                Ok(convert(&got.body, &opts))
            } else {
                Ok(got.body)
            }
        }
        Cmd::Decode { path } => {
            let text = read_file(path)?;
            htoon_core::decode::decode(&text)
        }
        Cmd::Mcp => {
            // The MCP crate stays HTTP-free; the CLI supplies the fetcher.
            let server = htoon_mcp::Server::new(Box::new(|url: &str| {
                fetch::fetch_html(url, 20).map(|f| f.body)
            }));
            htoon_mcp::serve_stdio(&server)?;
            Ok(String::new())
        }
        // Handled above, before any fallible step.
        Cmd::Hook { .. } => Ok("{}".to_string()),
        Cmd::Bench { .. } => Err("not implemented yet".to_string()),
    }
}

fn read_file(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}

/// Token counts use the o200k tokenizer as a stand-in for Claude's; the ratio
/// is what matters here, and it tracks closely enough to guide tuning.
fn count_tokens(s: &str) -> Result<usize, String> {
    let bpe = tiktoken_rs::o200k_base().map_err(|e| format!("tokenizer unavailable: {e}"))?;
    Ok(bpe.encode_with_special_tokens(s).len())
}

fn stats_line(html: &str, out: &str) -> String {
    match (count_tokens(html), count_tokens(out)) {
        (Ok(a), Ok(b)) => {
            let pct = if a == 0 {
                0.0
            } else {
                100.0 * (1.0 - b as f64 / a as f64)
            };
            format!("{a} -> {b} tokens ({pct:.1}% saved)\n")
        }
        _ => {
            let pct = 100.0 * (1.0 - out.len() as f64 / html.len().max(1) as f64);
            format!(
                "{} -> {} bytes ({pct:.1}% saved; tokenizer unavailable)\n",
                html.len(),
                out.len()
            )
        }
    }
}
