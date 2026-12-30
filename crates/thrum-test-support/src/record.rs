//! Text records of what the engine builds, kept beside the tests that check them.
//!
//! A record says what is true today. A change that alters it fails here with the difference and the command that
//! rewrites it, and the rewritten record is reviewed as part of the change's diff.

mod text;
pub use text::{UPDATE, check};

#[cfg(feature = "render-registry")]
mod graph;
#[cfg(feature = "render-registry")]
pub use graph::{GraphRecord, describe};

#[cfg(test)]
mod tests {
    use super::text::{UPDATE, compare, difference};
    use crate::Scratch;

    #[test]
    fn a_difference_names_the_heading_each_run_falls_under() {
        let before = "sky\n  chart A\n  chart B\nshadow\n  map\nencode\n";
        let after = "sky\n  chart A\n  chart C\nshadow\n  map\nlight\n  buffer\nencode\n";
        assert_eq!(
            difference(before, after),
            [
                "@ sky",
                "-   chart B",
                "+   chart C",
                "@ shadow",
                "+ light",
                "+   buffer",
            ]
        );
        assert_eq!(difference("", "first\n"), ["+ first"]);
        assert_eq!(difference(before, before), Vec::<String>::new());
    }

    #[test]
    fn a_changed_record_fails_with_its_difference_until_it_is_rewritten() {
        let scratch = Scratch::new("record");
        let path = scratch.join("records/graph.txt");
        let missing = compare(&path, "sky\n", false).expect_err("no record yet");
        assert!(missing.contains("+ sky"), "{missing}");
        assert!(
            missing.contains(&format!("{UPDATE}=1 ./dev gpu-tests --case '")),
            "{missing}"
        );
        compare(&path, "sky\n", true).expect("the record is written");
        compare(&path, "sky\n", false).expect("the record holds");
        let long = (0..99)
            .map(|line| format!("pass {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let changed = compare(&path, &long, false).expect_err("the record is out of date");
        assert!(changed.contains("- sky\n"), "{changed}");
        assert!(changed.contains("... and 40 more lines"), "{changed}");
    }
}
