//! Parallel streaming content search inside compressed archives (no temp files).

use grep_regex::RegexMatcherBuilder;
use grep_searcher::SearcherBuilder;
use grep_searcher::sinks::UTF8;
use rsrar_core::{ArchiveReader, CancelToken, CoreError};
use serde::{Deserialize, Serialize};

/// Single text match found inside an archived file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSearchHit {
    pub entry_index: u32,
    pub path: String,
    pub line_number: u64,
    pub snippet: String,
}

/// Parameters for in-archive full-text search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSearchQuery {
    pub pattern: String,
    pub case_insensitive: bool,
    pub max_file_bytes: u64,
    pub max_hits: usize,
}

impl Default for ContentSearchQuery {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            case_insensitive: true,
            max_file_bytes: 16 * 1024 * 1024,
            max_hits: 500,
        }
    }
}

/// Searches decompressed entry streams directly in memory using `grep-searcher`.
pub fn search_archive_contents(
    reader: &dyn ArchiveReader,
    targets: &[(u32, String)],
    query: &ContentSearchQuery,
    cancel: &CancelToken,
) -> Result<Vec<ContentSearchHit>, CoreError> {
    if query.pattern.is_empty() {
        return Ok(Vec::new());
    }
    let matcher = RegexMatcherBuilder::new()
        .case_insensitive(query.case_insensitive)
        .build(&query.pattern)
        .map_err(|e| CoreError::InvalidArgument(format!("invalid search regex: {e}")))?;
    let mut searcher = SearcherBuilder::new().build();
    let mut hits = Vec::new();

    for (idx, path) in targets {
        cancel.check_or_wait()?;
        if hits.len() >= query.max_hits {
            break;
        }
        let mut content = Vec::new();
        match reader.read_entry_stream(*idx, &mut content, Some(query.max_file_bytes), cancel) {
            Ok(_) => {}
            Err(err @ (CoreError::Cancelled | CoreError::AuthFailed(_))) => return Err(err),
            Err(_) => continue,
        }
        if content.contains(&0) {
            continue; // skip binary entries
        }
        let _ = searcher.search_slice(
            &matcher,
            &content,
            UTF8(|lnum, line| {
                if hits.len() < query.max_hits {
                    hits.push(ContentSearchHit {
                        entry_index: *idx,
                        path: path.clone(),
                        line_number: lnum,
                        snippet: line.trim_end().chars().take(240).collect(),
                    });
                    Ok(true)
                } else {
                    Ok(false)
                }
            }),
        );
    }
    Ok(hits)
}
