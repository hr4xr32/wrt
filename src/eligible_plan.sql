SELECT plan.monthly
  FROM plans plan JOIN companies firm ON firm.id=$1
 WHERE plan.code=$2 AND firm.enabled AND firm.owner=$3
   AND plan.capacity >= (SELECT count(*) FROM listings WHERE company=firm.id AND status IN ('published','pending'))
   AND plan.seats >= (SELECT count(*) FROM members WHERE company=firm.id)
   AND plan.branches >= 1 + cardinality(string_to_array(
       regexp_replace(coalesce(firm.profile->>'branches',''), E'\r?\n$', ''), E'\n'))
 FOR SHARE OF plan
