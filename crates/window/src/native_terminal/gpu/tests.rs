use super::*;

#[test]
fn only_an_explicit_opt_in_draws_sessions_and_terminals_whatever_the_setting() {
    let env = tsumugi_model::EnvironmentId::unbound();
    let session = Tab::Session(env.clone(), "a".into());
    let terminal = Tab::Terminal(env.clone(), 1);
    let draft = Tab::draft(env, "/repo");
    for tab in [&session, &terminal] {
        for setting in [None, Some("0"), Some("true")] {
            assert!(!enabled(setting, Some(tab)));
        }
        assert!(enabled(Some("1"), Some(tab)));
    }
    assert!(!enabled(Some("1"), Some(&draft)));
    assert!(!enabled(Some("1"), None));
    for renderer in [
        TerminalRenderer::Builtin,
        TerminalRenderer::Kitty,
        TerminalRenderer::Vte,
    ] {
        assert_eq!(chosen(None, renderer), renderer);
        assert_eq!(chosen(Some("1"), renderer), TerminalRenderer::Builtin);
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
