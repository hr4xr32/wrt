WITH purchase AS (
    SELECT id,plan<>$2 AS changing,
           CASE WHEN plan=$2 THEN greatest(valid_until,statement_timestamp())
                ELSE statement_timestamp() END AS starts_at
      FROM companies WHERE id=$1
), retired AS (
    DELETE FROM subscription_terms term USING purchase
     WHERE term.company=purchase.id AND (purchase.changing OR term.ends_at<=statement_timestamp())
    RETURNING term.value_rub * greatest(0,extract(epoch FROM term.ends_at - greatest(term.starts_at,statement_timestamp())))
                             / extract(epoch FROM term.ends_at-term.starts_at) AS remaining
), pricing AS (
    SELECT starts_at, starts_at+make_interval(months=>$3) AS paid_until,
           coalesce((SELECT sum(remaining) FROM retired),0) AS credit
      FROM purchase
), activated AS (
    INSERT INTO subscription_terms(invoice,company,starts_at,ends_at,value_rub)
    SELECT $4,$1,starts_at,
           paid_until + make_interval(secs=>floor(extract(epoch FROM paid_until-starts_at)*credit/$5::int)::float8),
           credit+$5::int
      FROM pricing RETURNING ends_at
)
UPDATE companies SET plan=$2,valid_until=activated.ends_at,trial=false FROM activated WHERE id=$1
