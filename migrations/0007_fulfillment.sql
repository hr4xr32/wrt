ALTER TABLE payments ADD COLUMN issue text NOT NULL DEFAULT '';
ALTER TABLE listings ADD COLUMN auto_expired boolean NOT NULL DEFAULT false;
CREATE INDEX unsettled_services ON payments(at) WHERE state='paid' AND issue<>'';
