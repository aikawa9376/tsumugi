use super::*;

#[test]
fn home_row_labels_are_short_and_prefix_free(){
    assert_eq!(labels(4),["a","s","d","f"]);
    for n in [26,27,52,100,676]{
        let mut keys=labels(n);
        assert_eq!(keys.len(),n);
        keys.sort();
        assert!(keys.iter().all(|key| key.len()<=2));
        assert!(keys.windows(2).all(|pair|!pair[1].starts_with(&pair[0])));
    }
}

#[test]
fn changed_rows_cancel_hints_even_outside_the_label() {
    let mut grid=felis_grid::Grid::new(2,20);
    let mut parser=felis_vt::Parser::new();
    parser.advance(&mut grid,b"abcdef0");
    let before=grid.screen().clone();
    parser.advance(&mut grid,b"\r\n");
    assert!(same_rows(&before,grid.screen()));
    parser.advance(&mut grid,b"x");
    assert!(!same_rows(&before,grid.screen()));
}
