-- A song somebody chose lies as a plain file in their music folder (`offline::shelf`): where, and what its tags say, as
-- JSON (`shelf::Told`). Both NULL: it is `<files dir>/<track>.audio`, as the smart cache's files are.
ALTER TABLE offline_file ADD COLUMN shelf TEXT;
ALTER TABLE offline_file ADD COLUMN told TEXT;
