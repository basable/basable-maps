-- migrate:up

-- Processing-object type `print` (key 1) of nanoservice
-- `print`: the registry row, the envelope partition INSIDE this
-- nanoservice's schema, and the typed spec/status tables hanging off the
-- partition by composite foreign key. The envelope owns identity,
-- generation, scheduling, deletion intent and claim authority; these tables
-- carry domain columns only (the Directive §3 invariant 1).
--
-- The registry row and the partition need the envelope parent's owner, the
-- `app` login this migration runs as, so they come first; the partition is
-- then handed to the nanoservice role, whose typed tables follow under
-- SET LOCAL ROLE. Every framework statement targets the partition, and the
-- typed tables reference the partition, so the role needs nothing on the
-- parent. RESET ROLE at the end: dbmate records this version in the same
-- transaction, and the role may not write the ledger.

INSERT INTO basable.processing_object_type (key, name) VALUES (1, 'print');

CREATE TABLE nano_print.processing_object_print
    PARTITION OF basable.processing_object FOR VALUES IN (1)
    WITH (fillfactor = 90);
ALTER TABLE nano_print.processing_object_print OWNER TO nano_print;

SET LOCAL ROLE nano_print;
SET LOCAL search_path = nano_print;

-- Desired state only.
CREATE TABLE print_spec (
    id UUID PRIMARY KEY,
    processing_object_type_key SMALLINT NOT NULL DEFAULT 1
        CHECK (processing_object_type_key = 1),
    request JSONB NOT NULL, -- immutable (trigger below)
    request_hash TEXT NOT NULL, -- immutable (trigger below)
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (processing_object_type_key, id)
        REFERENCES processing_object_print (processing_object_type_key, id)
        ON DELETE CASCADE
);

-- Identity columns can never be retargeted, whatever the query.
CREATE FUNCTION reject_print_spec_identity_change()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.request IS DISTINCT FROM OLD.request
       OR NEW.request_hash IS DISTINCT FROM OLD.request_hash THEN
        RAISE EXCEPTION 'print identity is immutable (attempted change on %)', OLD.id
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_print_spec_identity_immutable
    BEFORE UPDATE ON print_spec
    FOR EACH ROW EXECUTE FUNCTION reject_print_spec_identity_change();

-- Observed state only, written exclusively under exact claim authority
-- (fenced completions and Claim::write_status). No unfenced writer exists.
CREATE TABLE print_status (
    id UUID PRIMARY KEY,
    processing_object_type_key SMALLINT NOT NULL DEFAULT 1
        CHECK (processing_object_type_key = 1),
    phase TEXT NOT NULL,
    object_key TEXT,
    bytes BIGINT,
    width_px INTEGER,
    height_px INTEGER,
    failure TEXT,
    -- Declared-effect slot (uncomment when an adapter uses Strategy::Declared):
    -- effect_operation VARCHAR(64),
    -- effect_key TEXT,
    -- effect_declared_at TIMESTAMPTZ,
    -- effect_detail JSONB,
    -- CHECK ((effect_operation IS NULL) = (effect_key IS NULL) AND (effect_operation IS NULL) = (effect_declared_at IS NULL)),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (processing_object_type_key, id)
        REFERENCES processing_object_print (processing_object_type_key, id)
        ON DELETE CASCADE
);

RESET ROLE;

-- migrate:down
SET LOCAL ROLE nano_print;
SET LOCAL search_path = nano_print;
DROP TABLE IF EXISTS print_status;
DROP TABLE IF EXISTS print_spec;
DROP FUNCTION IF EXISTS reject_print_spec_identity_change();
RESET ROLE;
DROP TABLE IF EXISTS nano_print.processing_object_print;
DELETE FROM basable.processing_object_type WHERE key = 1 AND name = 'print';
