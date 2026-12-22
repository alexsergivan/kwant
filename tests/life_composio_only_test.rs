//! Only kwant Life's own reader runs a Composio tool by slug (onboarding spec §5.4, slice G1e):
//! `ComposioApi::execute_tool` is called from `life::composio::run` and `run_send` and nowhere
//! else, and Life never goes through the bots' meta tool or their MCP connection. A source scan;
//! `#[cfg(test)]` code and `tests/` are skipped.

mod lex;

use lex::{enclosing, fns, is_i, is_p, src_files, T};

#[test]
fn only_life_composio_calls_execute_tool() {
    let files = src_files();
    let mut sites = Vec::new();
    let mut problems = Vec::new();
    for (rel, toks) in &files {
        let funcs = fns(toks);
        for k in 0..toks.len() {
            if is_i(toks.get(k), "execute_tool") && is_p(toks.get(k + 1), "(") && !(k > 0 && is_i(toks.get(k - 1), "fn")) {
                let f = enclosing(&funcs, k).map(|f| f.name.clone()).unwrap_or_else(|| "<no fn>".into());
                sites.push((rel.clone(), f));
            }
            if rel.starts_with("life/") {
                match &toks[k].t {
                    T::Str(s) if s.contains("COMPOSIO_MULTI_EXECUTE_TOOL") => {
                        problems.push(format!("{rel}:{} names the bots' meta tool", toks[k].line))
                    }
                    T::Ident(i) if i == "connect_call" => problems.push(format!("{rel}:{} uses the bots' Composio connection", toks[k].line)),
                    _ => {}
                }
            }
        }
    }
    sites.sort();
    sites.dedup();
    let want = vec![("life/composio.rs".to_string(), "run".to_string()), ("life/composio.rs".to_string(), "run_send".to_string())];
    assert_eq!(sites, want, "execute_tool is called from {sites:?}");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
