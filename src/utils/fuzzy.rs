use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

pub(crate) fn fuzzy_score(haystack: &str, needle_lower: &str) -> Option<i64> {
    SkimMatcherV2::default().fuzzy_match(haystack, needle_lower)
}

pub(crate) fn fuzzy_match(haystack: &str, needle_lower: &str) -> bool {
    fuzzy_score(haystack, needle_lower).is_some()
}
