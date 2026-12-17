CREATE TABLE sms_reservations (
    requester text NOT NULL,
    reserved_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX sms_reservation_age ON sms_reservations(reserved_at);
