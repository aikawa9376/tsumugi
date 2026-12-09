use super::*;

#[test]
fn a_snapshot_pair_opens_a_diff_in_the_order_selected() {
    let point = |number, commit: &str| TurnSnapshot {
        number,
        commit: commit.into(),
        kind: TurnSnapshotKind::Turn,
        at_ms: 0,
    };
    let (one, three) = (point(1, "old"), point(3, "new"));
    assert_eq!(
        comparison(Some(&three), Some(&one)),
        Some(Spot::Files(Rev::Range("new".into(), "old".into())))
    );
    assert_eq!(comparison(Some(&one), Some(&one)), None);
    assert_eq!(comparison(Some(&one), None), None);
}
