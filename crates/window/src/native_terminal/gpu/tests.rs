use super::*;

#[test]
fn the_gpu_draws_built_in_sessions_and_terminals_unless_told_not_to() {
    use TerminalRenderer::{Builtin, Kitty, Vte};
    let env = tsumugi_model::EnvironmentId::unbound();
    let session = Tab::Session(env.clone(), "a".into());
    let terminal = Tab::Terminal(env.clone(), 1);
    let draft = Tab::draft(env, "/repo");
    for tab in [&session, &terminal] {
        assert!(enabled(None, Builtin, Some(tab)));
        assert!(!enabled(Some("0"), Builtin, Some(tab)));
        for other in [Kitty, Vte] {
            assert!(!enabled(None, other, Some(tab)));
            assert!(enabled(Some("1"), other, Some(tab)));
        }
    }
    assert!(!enabled(None, Builtin, Some(&draft)));
    assert!(!enabled(None, Builtin, None));
    for renderer in [Builtin, Kitty, Vte] {
        assert_eq!(chosen(None, renderer), renderer);
        assert_eq!(chosen(Some("0"), renderer), renderer);
        assert_eq!(chosen(Some("1"), renderer), Builtin);
    }
}

#[test]
fn a_scaled_grid_reports_css_cells_and_fits_only_whole_physical_cells() {
    let metrics = CellMetrics {
        width: 17,
        height: 39,
        ascent: 30,
    };
    let size = grid_size([1376, 944], metrics, 2.5);
    assert_eq!((size.cols, size.rows), (80, 24));
    assert_eq!((size.cell_width, size.cell_height), (6.8, 15.6));
    let tiny = grid_size([3, 1], metrics, 1.0);
    assert_eq!((tiny.cols, tiny.rows), (1, 1));
}
