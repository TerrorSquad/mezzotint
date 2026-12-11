//! Find for several folders at once (organizers, tag lists: whatever `list_page_of` reads): how many one press reads,
//! and the words the box and the arrivals panel say for them. The Find screen (`find_screen.rs`) holds the reads.

use crate::listing::plural;

/// The most folders one Find reads; the rest wait where they were (the box, the arrivals panel).
pub const MAX_FOLDERS: usize = 20;

/// "folders", or "organizers" when every address is one: the panel's plural noun.
#[must_use]
pub fn nouns(urls: &[String]) -> &'static str {
    if urls.iter().all(|u| crate::find::noun(u) == "organizer") {
        "organizers"
    } else {
        "folders"
    }
}

/// What the box's button (or the arrivals panel's) says for `n` list addresses: "Find galleries in 3 folders".
#[must_use]
pub fn find_label(urls: &[String]) -> String {
    format!("Find galleries in {} {}", urls.len().min(MAX_FOLDERS), nouns(urls))
}

/// The line under the box when more list addresses came than one Find reads.
#[must_use]
pub fn over_cap(left: usize) -> String {
    format!(
        "Find reads {MAX_FOLDERS} folders at a time: {} left for the next one.",
        plural(left, "address", "addresses")
    )
}

#[cfg(test)]
mod tests {
    use super::{MAX_FOLDERS, find_label, nouns, over_cap};

    #[test]
    fn labels_count_the_folders() {
        let f =
            |n: usize, path: &str| -> Vec<String> { (0..n).map(|i| format!("https://example.org{path}{i}")).collect() };
        let folders = f(3, "/showfavorites.php?userid=1&folderid=");
        assert_eq!(find_label(&folders), "Find galleries in 3 folders");
        assert_eq!(nouns(&f(2, "/organizer/1/a")), "organizers");
        assert_eq!(
            find_label(&f(25, "/organizer/1/a")),
            format!("Find galleries in {MAX_FOLDERS} organizers")
        );
        assert_eq!(
            over_cap(3),
            "Find reads 20 folders at a time: 3 addresses left for the next one."
        );
    }
}
