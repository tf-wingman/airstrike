-- Keep the user's stop across a server restart before the executor sees it.
ALTER TABLE execution.run ADD COLUMN stop_requested_at timestamptz;

UPDATE execution.run SET stop_requested_at = updated_at WHERE status = 'stopping';
