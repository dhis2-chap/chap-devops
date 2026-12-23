use super::*;

#[test]
fn long_output_is_cut_to_one_readable_line() {
    assert_eq!(first_line("\n\n  hello  \nworld\n"), "hello");
    assert_eq!(first_line(""), "");
    let long = "x".repeat(400);
    let cut = first_line(&long);
    assert_eq!(cut.chars().count(), 120);
    assert!(cut.ends_with("..."));
}
