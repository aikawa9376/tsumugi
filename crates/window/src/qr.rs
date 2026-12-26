#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_have_a_four_module_white_border_and_stable_pixels() {
        for address in [
            "192.168.1.3:47130".to_owned(),
            format!("tc{}", "abc_-".repeat(100)),
        ] {
            let (size, svg) = svg_path(&address).unwrap();
            assert_eq!(svg_path(&address).unwrap(), (size, svg.clone()));
            assert!(svg.contains(&format!("viewBox=\"0 0 {size} {size}\"")));
            assert!(svg.contains("fill=\"#fff\""));
            assert_eq!(svg.matches("<path ").count(), 1);
            assert!(svg.contains("M4 4h"));
            assert!(svg.contains(&format!("M4 {}h", size - 5)));
        }
    }

    #[test]
    fn invalid_input_is_never_echoed() {
        assert!(svg_path("").is_err());
        let long = "x".repeat(5000);
        assert!(!svg_path(&long).unwrap_err().contains(&long));
    }
}
