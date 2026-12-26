-- Names in other scripts are read by better rules, Japanese by its grammar (chorus-readings). What they are sorted by
-- is read anew when the store opens (`sorts_as.rs`), as after 0055. Nothing given by a person or a source is lost:
-- `sorts_as` only ever holds what the program worked out, and an artist's own sort name still goes first.
UPDATE artist_alias SET sorts_as = NULL WHERE sorts_as IS NOT NULL AND text GLOB '*[^ -ɏ]*';
UPDATE release_alias SET sorts_as = NULL WHERE sorts_as IS NOT NULL AND text GLOB '*[^ -ɏ]*';
UPDATE track SET sorts_as = NULL WHERE sorts_as IS NOT NULL AND title GLOB '*[^ -ɏ]*';
UPDATE artist_credit_part SET sorts_as = NULL WHERE sorts_as IS NOT NULL AND credited_as GLOB '*[^ -ɏ]*';
