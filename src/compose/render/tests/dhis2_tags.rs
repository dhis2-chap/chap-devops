//! The DHIS2 version the seed script reads from an image tag.

use super::components::dhis2_spec;
use super::*;

/// The one-shot compares the version of the dump with the version of the tag
/// in the shell. It must read a tag as [`dhis2_version_number`] does.
///
/// [`dhis2_version_number`]: crate::components::dhis2_version_number
#[cfg(unix)]
#[test]
fn the_seed_script_reads_a_tag_as_the_command_line_does() {
    let text = render_dhis2(&dhis2_spec());
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("tag_n="))
        .expect("the seed script reads the tag");
    // Compose turns `$$` into `$` before the shell gets the script.
    let script = format!("{}\necho \"$tag_n\"", line.trim().replace("$$", "$"));
    for tag in [
        "2.42",
        "2.42.7.1",
        "2.41",
        "42",
        "42.7",
        "41.11",
        "42.7.1-20261211T150435Z",
        "master",
        "latest",
        "7f3a9c2",
        "20261211",
    ] {
        let out = std::process::Command::new("sh")
            .args(["-c", &script])
            .env(crate::components::DHIS2_TAG_ENV_VAR, tag)
            .output()
            .expect("sh runs");
        let read = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let expected = crate::components::dhis2_version_number(tag)
            .map(|number| (2000 + number).to_string())
            .unwrap_or_default();
        assert_eq!(read, expected, "{tag}: {out:?}");
    }
}
