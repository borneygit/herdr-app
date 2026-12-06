/// Whether this binary was compiled in sealed mode.
pub fn is_sealed() -> bool {
    sealed_from(option_env!("HERDR_SEALED"))
}

pub fn sealed_from(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

#[cfg(test)]
mod tests {
    use super::sealed_from;

    #[test]
    fn only_one_enables_sealed_mode() {
        assert!(sealed_from(Some("1")));
        assert!(!sealed_from(Some("0")));
        assert!(sealed_from(Some(" 1 ")));
        assert!(!sealed_from(Some("")));
        assert!(!sealed_from(None));
    }
}
