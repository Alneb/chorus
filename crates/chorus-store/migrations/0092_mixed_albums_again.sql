-- Two albums of one name that stand mixed were given up for good when no search found the other one (namesake.rs).
-- They are looked at once more, by what stands on them. Those that were parted once, and maybe put back by a person,
-- stay as they are.
DELETE FROM match_label
 WHERE kind = 'namesake' AND json_array_length(subjects) = 1
   AND NOT EXISTS (SELECT 1 FROM event e JOIN release r ON r.id = json_extract(e.payload, '$.id')
                    WHERE e.kind = 'set_override' AND json_extract(e.payload, '$.entity') = 'release'
                      AND json_extract(e.payload, '$.moved') > 0
                      AND r.uuid = json_extract(match_label.subjects, '$[0]'));
