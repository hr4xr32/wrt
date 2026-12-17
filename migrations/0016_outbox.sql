ALTER TABLE notification_log
    ADD COLUMN attempts int NOT NULL DEFAULT 0,
    ADD COLUMN next_attempt timestamptz NOT NULL DEFAULT now(),
    ADD COLUMN last_http integer;
CREATE INDEX deliveries_due ON notification_log(channel,next_attempt,id)
    WHERE status IN ('queued','sending');

CREATE FUNCTION schedule_channels() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO notification_log(uid,channel,recipient,body,link)
    SELECT id,'email',email,NEW.body,coalesce(NEW.link,'') FROM accounts
    WHERE id=NEW.uid AND NOT deleted AND email_alerts AND email<>'';
    INSERT INTO notification_log(uid,channel,recipient,body,link)
    SELECT account.id,'push',device.endpoint,NEW.body,coalesce(NEW.link,'')
    FROM accounts account JOIN push_subscriptions device ON device.uid=account.id
    WHERE account.id=NEW.uid AND NOT account.deleted AND account.push_alerts
    ORDER BY device.id DESC LIMIT 10;
    RETURN NULL;
END $$;
CREATE TRIGGER alert_channels AFTER INSERT ON alerts
    FOR EACH ROW EXECUTE FUNCTION schedule_channels();
