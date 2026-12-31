-- Preserve the identity of the first interpretation when the parser changes.
ALTER TABLE execution.report
    ADD COLUMN parser_revision text NOT NULL DEFAULT 'native-v1' CHECK (parser_revision <> '');

ALTER TABLE execution.report
    ALTER COLUMN parser_revision DROP DEFAULT;
