//! The chapters of a video (a start time and a topic name, as the page lists them) as picking uses them: a hint for what a stretch is
//! about, and a change of topic where one ends and the next begins.

use crate::intake::Chapter;
use crate::moments::clock;
use crate::speech::Sentence;

/// The chapters of one video, in order. Empty for a video without any, which then picks exactly as it did before chapters were read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapters {
    list: Vec<Chapter>,
}

impl Chapters {
    /// The chapters of a page, put in order; one that ends before it starts or has no name is left out.
    pub fn new(chapters: &[Chapter]) -> Self {
        let mut list: Vec<Chapter> = chapters
            .iter()
            .filter(|chapter| chapter.end > chapter.start && !chapter.title.trim().is_empty())
            .cloned()
            .collect();
        list.sort_by(|a, b| a.start.total_cmp(&b.start));
        Self { list }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Which chapter (counted from 0) the moment `time` is in; `None` between chapters or when there are none.
    pub fn at(&self, time: f64) -> Option<usize> {
        let after = self.list.partition_point(|chapter| chapter.start <= time);
        after.checked_sub(1).filter(|at| time < self.list[*at].end)
    }

    /// The chapter (counted from 1) a sentence is in: where it starts.
    pub fn of_sentence(&self, sentence: &Sentence) -> Option<usize> {
        self.at(sentence.start).map(|at| at + 1)
    }

    /// The line that marks where chapter `number` begins in a transcript shown to the model; `None` when there is no such chapter.
    pub fn heading(&self, number: Option<usize>) -> Option<String> {
        let number = number?;
        self.title(number)
            .map(|title| format!("== Chapter {number}: {title} ==\n"))
    }

    pub fn title(&self, number: usize) -> Option<&str> {
        self.list
            .get(number.checked_sub(1)?)
            .map(|chapter| chapter.title.trim())
    }

    /// The first and last sentence (numbered from 1) that lie in the same chapter as sentence `number`; `None` when it is between chapters.
    pub fn fence(&self, sentences: &[Sentence], number: usize) -> Option<(usize, usize)> {
        let at = self.at(sentences[number - 1].start)?;
        let chapter = &self.list[at];
        let first =
            sentences[..number].partition_point(|sentence| sentence.start < chapter.start) + 1;
        let last =
            number + sentences[number..].partition_point(|sentence| sentence.start < chapter.end);
        Some((first, last))
    }

    /// When chapter `number` (counted from 1) starts, in seconds.
    pub fn start_of(&self, number: usize) -> Option<f64> {
        self.list
            .get(number.checked_sub(1)?)
            .map(|chapter| chapter.start)
    }

    /// The chapters that lie between `from` and `until` seconds, as lines for the request: "Chapter 3 [0:05:03-0:08:14] Title".
    pub fn listing(&self, from: f64, until: f64) -> String {
        self.list
            .iter()
            .enumerate()
            .filter(|(_, chapter)| chapter.start < until && chapter.end > from)
            .map(|(at, chapter)| {
                format!(
                    "Chapter {} [{}-{}] {}\n",
                    at + 1,
                    clock(chapter.start),
                    clock(chapter.end),
                    chapter.title.trim()
                )
            })
            .collect()
    }

    /// What identifies these chapters, for deciding whether answers saved with some are still the answers.
    pub fn basis(&self) -> Vec<(u64, String)> {
        self.list
            .iter()
            .map(|chapter| (chapter.start.round() as u64, chapter.title.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters() -> Chapters {
        let at = |start: f64, end: f64, title: &str| Chapter {
            start,
            end,
            title: title.into(),
        };
        Chapters::new(&[
            at(100.0, 200.0, "Second"),
            at(0.0, 100.0, "First"),
            at(300.0, 400.0, "Fourth"),
            at(50.0, 40.0, "Backwards"),
            at(200.0, 300.0, " "),
        ])
    }

    fn talk(starts: &[f64]) -> Vec<Sentence> {
        starts
            .iter()
            .map(|start| Sentence {
                text: "x.".into(),
                start: *start,
                end: start + 1.0,
                first_word: 0,
                word_count: 1,
            })
            .collect()
    }

    #[test]
    fn chapters_are_put_in_order_and_a_moment_is_in_the_one_it_falls_in() {
        let chapters = chapters();
        assert_eq!(chapters.at(0.0), Some(0));
        assert_eq!(chapters.at(99.9), Some(0));
        assert_eq!(chapters.at(100.0), Some(1));
        // Chapter 3 had no name and is left out, so 250 s is between chapters.
        assert_eq!(chapters.at(250.0), None);
        assert_eq!(chapters.at(350.0), Some(2));
        assert_eq!(chapters.at(500.0), None);
        assert_eq!(chapters.title(3), Some("Fourth"));
        assert!(Chapters::default().at(5.0).is_none());
    }

    #[test]
    fn the_fence_of_a_sentence_is_the_sentences_of_its_chapter() {
        let sentences = talk(&[0.0, 40.0, 99.0, 100.0, 150.0, 199.0, 210.0, 350.0]);
        let chapters = chapters();
        assert_eq!(chapters.fence(&sentences, 2), Some((1, 3)));
        assert_eq!(chapters.fence(&sentences, 4), Some((4, 6)));
        assert_eq!(chapters.fence(&sentences, 7), None);
        assert_eq!(chapters.fence(&sentences, 8), Some((8, 8)));
    }

    #[test]
    fn the_listing_has_the_chapters_that_touch_the_part_and_their_times() {
        let listing = chapters().listing(150.0, 350.0);
        assert!(
            listing.contains("Chapter 2 [0:01:40-0:03:20] Second"),
            "{listing}"
        );
        assert!(
            listing.contains("Chapter 3 [0:05:00-0:06:40] Fourth"),
            "{listing}"
        );
        assert!(!listing.contains("First"));
    }
}
