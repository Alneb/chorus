-- The words of the search index, to find the one a mistyped word was meant to be [G-027]. A view of
-- `doc_search` that holds nothing itself.
CREATE VIRTUAL TABLE doc_search_words USING fts5vocab(doc_search, row);
