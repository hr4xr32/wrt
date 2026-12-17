CREATE TABLE subscription_terms (
    invoice uuid PRIMARY KEY REFERENCES payments,
    company int NOT NULL REFERENCES companies,
    starts_at timestamptz NOT NULL,
    ends_at timestamptz NOT NULL,
    value_rub numeric(24,8) NOT NULL CHECK(value_rub>0),
    CHECK(ends_at>starts_at)
);
CREATE INDEX active_company_terms ON subscription_terms(company,ends_at);

WITH history AS (
    SELECT pay.id, pay.company, pay.settled, pay.months, pay.amount, firm.valid_until,
           sum(pay.months) OVER recent AS cumulative_months,
           bool_and(pay.product=firm.plan) OVER recent AS current_plan
      FROM payments pay JOIN companies firm ON firm.id=pay.company
     WHERE pay.state='paid' AND NOT firm.trial AND firm.valid_until>now()
    WINDOW recent AS (PARTITION BY pay.company ORDER BY pay.settled DESC,pay.id DESC
                      ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)
), periods AS (
    SELECT id,company,amount,
           greatest(settled,valid_until-make_interval(months=>cumulative_months::int)) AS starts_at,
           valid_until-make_interval(months=>cumulative_months::int-months) AS ends_at
      FROM history WHERE current_plan
)
INSERT INTO subscription_terms(invoice,company,starts_at,ends_at,value_rub)
SELECT id,company,starts_at,ends_at,amount FROM periods WHERE ends_at>greatest(starts_at,now());
