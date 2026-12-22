-- What the server said beside the cursor (`SyncPage::mark`): sent back with it, so that a server
-- restored from a backup is recognised once its log has grown past our cursor again.
ALTER TABLE sync_state ADD COLUMN mark INTEGER;
-- What the mirrored answers could hold when they were copied (`MIRROR_SHAPE`, the server's and ours): after an
-- upgrade of either, one fresh snapshot brings the new fields. NULL: from before anybody kept count.
ALTER TABLE sync_state ADD COLUMN shape INTEGER;
