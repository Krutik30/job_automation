//! Migration hygiene (static; no database): versions are unique and
//! strictly increasing, names follow `YYYYMMDDNNNN_name.sql`, and recent
//! migrations have a manual rollback script. Future-dated versions are
//! allowed (the sequence ran ahead of the calendar) but every new file must
//! sort after the newest existing one.

use std::fs;

fn versions() -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = fs::read_dir("migrations")
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".sql"))
        .map(|n| (n.split('_').next().unwrap().parse::<u64>().unwrap_or_else(|_| panic!("bad migration name {n}")), n))
        .collect();
    out.sort();
    out
}

#[test]
fn versions_are_unique_and_well_formed() {
    let v = versions();
    assert!(!v.is_empty());
    for w in v.windows(2) {
        assert!(w[0].0 < w[1].0, "duplicate version: {} / {}", w[0].1, w[1].1);
    }
    for (version, name) in &v {
        assert_eq!(version.to_string().len(), 12, "{name}: use YYYYMMDDNNNN");
        let month = (version / 1_000_000) % 100;
        let day = (version / 10_000) % 100;
        assert!((1..=12).contains(&month) && (1..=31).contains(&day), "{name}: invalid date part");
    }
}

#[test]
fn recent_migrations_have_rollback_scripts() {
    for (version, name) in versions().into_iter().filter(|(v, _)| *v >= 202612200001) {
        let down = format!("migrations_rollback/{}", name.replace(".sql", ".down.sql"));
        assert!(fs::metadata(&down).is_ok(), "{name} has no rollback script ({down})");
        let _ = version;
    }
}

#[test]
fn vector_migration_does_not_require_pgvector() {
    for (_, name) in versions() {
        let text = fs::read_to_string(format!("migrations/{name}")).unwrap().to_lowercase();
        assert!(!text.contains("create extension") || !text.contains("vector"), "{name}: pgvector must stay optional");
    }
}
