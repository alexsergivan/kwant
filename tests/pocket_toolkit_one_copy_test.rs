//! pa12 L3: the pocket toolkit keeps one copy of the draw, the vote counts and the text match.
//! A kit that needs them (Secret Santa, gather, quiz, and later `made`) uses the toolkit's copy
//! through `crate::pocket::toolkit` or the old re-exported paths, so a fix lands everywhere. This
//! reads every file under src/ and finds each definition exactly once, in its home.

use kwnt::pocket::{gather, santa, split, toolkit};
use std::path::{Path, PathBuf};

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// `(path under src/, line number)` of every line defining `fn <name>(` or `fn <name><`.
fn definitions(name: &str) -> Vec<(String, usize)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    rs_files(&root, &mut paths);
    paths.sort();
    let (paren, generic) = (format!("fn {name}("), format!("fn {name}<"));
    let mut found = Vec::new();
    for p in &paths {
        let text = std::fs::read_to_string(p).unwrap();
        for (i, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            if code.contains(&paren) || code.contains(&generic) {
                found.push((p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), i + 1));
            }
        }
    }
    found
}

#[test]
fn each_toolkit_function_is_defined_exactly_once_in_its_home() {
    let homes = [
        ("draw_loop", "pocket/toolkit.rs"),
        ("insert_into_loop", "pocket/toolkit.rs"),
        ("count_ranked", "pocket/toolkit.rs"),
        ("count_one_pick", "pocket/toolkit.rs"),
        ("match_text", "kits/quiz/matching.rs"),
        ("normalise", "kits/quiz/matching.rs"),
        // pa12-money: the Split kit's money maths, shared with made apps' split_add and settle
        // (parse_amount, balances and settle are common names elsewhere; the fn-pointer test
        // below pins those)
        ("strip_marks", "pocket/toolkit.rs"),
        ("shares", "pocket/toolkit.rs"),
    ];
    for (name, home) in homes {
        let found = definitions(name);
        assert_eq!(found.len(), 1, "fn {name} must be defined once under src/, found {found:?}");
        assert_eq!(found[0].0, home, "fn {name} lives in src/{home}, found {found:?}");
    }
}

#[test]
fn the_old_paths_are_the_toolkit_items() {
    // Same function items, not copies: a cast to the same fn pointer type compiles only when the
    // signatures match, and the pointers are equal only when they name one function.
    type Draw = fn(usize, &dyn Fn(usize, usize) -> bool, &mut toolkit::Rng) -> Result<Vec<usize>, toolkit::Block>;
    assert_eq!(santa::draw_loop as Draw as usize, toolkit::draw_loop as Draw as usize);
    type Count = fn(&[Vec<usize>], &[usize]) -> toolkit::Tally;
    assert_eq!(gather::count_ranked as Count as usize, toolkit::count_ranked as Count as usize);
    assert_eq!(gather::count_one_pick as Count as usize, toolkit::count_one_pick as Count as usize);
    assert_eq!(santa::MIN_PEOPLE, toolkit::MIN_PEOPLE);
    // The types are shared too: a toolkit Rng drives santa's draw and gather's Tally is the toolkit's.
    let apart = |_: usize, _: usize| false;
    let order = santa::draw_loop(4, &apart, &mut toolkit::Rng::seeded(7)).unwrap();
    assert_eq!(order, toolkit::draw_loop(4, &apart, &mut santa::Rng::seeded(7)).unwrap(), "same seed, same loop");
    let t: gather::Tally = toolkit::count_one_pick(&[vec![1], vec![1], vec![0]], &[0, 1]);
    assert_eq!(t.outcome, toolkit::Outcome::Winner { option: 1 });
    // And the quiz's text match is reachable from the toolkit.
    assert_eq!(toolkit::normalise("The U.S.A."), "usa");
    assert_eq!(toolkit::match_text("Lionel Messi", "lionel messi", &[]), toolkit::TextMatch::Correct);
}

/// pa12-money: the settle.py vectors (trip-split-kit/src/settle.py, ported in split.rs's tests)
/// pass through the toolkit, and the Split kit's old paths are the same items.
#[test]
fn the_settle_py_vectors_pass_through_the_toolkit() {
    use toolkit::{balances, fmt, parse_amount, settle, shares, Currency, MathCost, MathPayment};
    let eur = Currency::of("EUR").unwrap();
    let cur = |c: &str| Currency::of(c).unwrap();
    // parse_amount
    assert_eq!(parse_amount("12,5", eur), Ok(1250));
    assert_eq!(parse_amount("€ 0.07", eur), Ok(7));
    assert_eq!(parse_amount("1.234,50", eur), Err("amount_bad"));
    assert_eq!(parse_amount("12.345", eur), Err("amount_bad"));
    assert_eq!(parse_amount("0", eur), Err("amount_zero"));
    assert_eq!(parse_amount("1000000.01", eur), Err("amount_too_big"));
    assert_eq!(parse_amount("1500", cur("JPY")), Ok(1500));
    assert_eq!(parse_amount("15.5", cur("JPY")), Err("amount_bad"));
    // shares: the payer takes the leftover cent; not in the split, list order does
    assert_eq!(shares(10000, 2, &[0, 2, 4]), vec![(0, 3333), (2, 3334), (4, 3333)]);
    assert_eq!(shares(100, 0, &[1, 2, 3]), vec![(1, 34), (2, 33), (3, 33)]);
    assert_eq!(shares(4723, 3, &[0, 1, 2, 3, 4]), vec![(0, 944), (1, 944), (2, 944), (3, 947), (4, 944)]);
    assert_eq!(shares(100, 0, &[3, 1, 2, 1]), vec![(1, 34), (2, 33), (3, 33)]);
    // fmt
    assert_eq!(fmt(4210, eur), "€42.10");
    assert_eq!(fmt(123456, cur("PLN")), "1,234.56 zł");
    assert_eq!(fmt(1500, cur("JPY")), "¥1,500");
    assert_eq!(fmt(-4210, eur), "\u{2212}€42.10");
    // settle: the Lisbon trip
    let all = vec![0, 1, 2, 3, 4];
    let costs: Vec<MathCost> = [("38,50", 3, all.clone()), ("612", 0, all.clone()), ("47.23", 3, all.clone()), ("31.80", 1, vec![1, 2, 3]), ("12.40", 1, all.clone()), ("143.50", 2, all.clone()), ("100", 2, vec![0, 2, 4]), ("54", 4, vec![1, 2, 3, 4])]
        .into_iter()
        .map(|(a, p, s)| MathCost { cents: parse_amount(a, eur).unwrap(), paid_by: p, split: s })
        .collect();
    let nets = |p: &[MathPayment]| balances(5, &costs, p).iter().map(|b| b.net).collect::<Vec<i64>>();
    let lines = settle(&nets(&[]));
    assert_eq!(lines, vec![(1, 0, 15062), (3, 0, 9378), (3, 2, 1534), (4, 0, 16355)]);
    assert_eq!(settle(&nets(&[MathPayment { from: 1, to: 0, cents: 15062 }])), lines[1..].to_vec());
    assert_eq!(settle(&[-3000, -7000, 7000, 3000]), vec![(0, 3, 3000), (1, 2, 7000)], "exact pairs first");

    // The Split kit's paths are the toolkit's items, not copies
    type Settle = fn(&[i64]) -> Vec<(usize, usize, i64)>;
    assert_eq!(split::settle as Settle as usize, toolkit::settle as Settle as usize);
    type Shares = fn(i64, usize, &[usize]) -> Vec<(usize, i64)>;
    assert_eq!(split::shares as Shares as usize, toolkit::shares as Shares as usize);
    type Parse = fn(&str, toolkit::Currency) -> Result<i64, &'static str>;
    assert_eq!(split::parse_amount as Parse as usize, toolkit::parse_amount as Parse as usize);
    let c: split::Currency = eur;
    assert_eq!(split::fmt(103943, c), toolkit::fmt(103943, eur));
    assert_eq!(split::MAX_MINOR, toolkit::MAX_MINOR);
}
