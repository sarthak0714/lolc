//! Network smoke test: `cargo test --release -- --ignored --nocapture`

/// Needs the League client running: `cargo test --release lcu -- --ignored --nocapture`
#[test]
#[ignore]
fn lcu_client_reachable() {
    let phase = lolc::lcu::probe().expect("LCU");
    println!("League client gameflow phase: {phase}");
}

#[test]
#[ignore]
fn ddragon_and_patch_notes_load() {
    let agent = lolc::net::web_agent();
    let s = lolc::ddragon::load(&agent).expect("ddragon");
    println!("ddragon {}: {} champs, {} items, {} runes, {} spells",
        s.version, s.champs_by_key.len(), s.items.len(), s.runes.len(), s.spells.len());
    assert!(s.champs_by_key.len() > 150);
    let legendaries = s.items.values().filter(|i| i.is_legendary()).count();
    let boots = s.items.values().filter(|i| i.is_boots() && i.on_sr).count();
    println!("{legendaries} legendary items, {boots} boots");
    assert_eq!(s.resolve_champ("Wukong", "MonkeyKing").as_deref(), Some("MonkeyKing"));

    let n = lolc::patch::load(&agent).expect("patch notes");
    println!("{} ({}) — {} change blocks", n.title, n.url, n.changes.len());
    for (h, b) in n.changes.iter().take(2) {
        println!("--- {h}\n{}", b.chars().take(300).collect::<String>());
    }
    assert!(!n.changes.is_empty());
}
