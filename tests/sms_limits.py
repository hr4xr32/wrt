"""Check rolling SMS reservations in the disposable database from tests/run.sh."""
import os
import re
import subprocess
from concurrent.futures import ThreadPoolExecutor

import requests

base = os.environ['TEST_URL']
database = os.environ['DATABASE_URL']
if not re.fullmatch(r'postgres:///takt_test_\d+', database):
    raise RuntimeError('Requires a disposable test database')


def sql(statement):
    return subprocess.check_output(['psql', database, '-XAtq', '-v', 'ON_ERROR_STOP=1', '-c', statement], text=True).strip()


def request_code(index):
    return requests.post(base+'/api/code', json={'phone': f'70000001{index:03d}'},
                         headers={'Origin': base}, timeout=5).status_code


def race(start):
    with ThreadPoolExecutor(max_workers=2) as workers:
        assert sorted(workers.map(request_code, [start, start+1])) == [200, 429]


sql('DELETE FROM sms_reservations')
assert request_code(0) == 200
assert request_code(0) == 429
assert sql('SELECT count(*) FROM sms_reservations') == '1'
sql('INSERT INTO sms_reservations(requester) SELECT requester FROM sms_reservations CROSS JOIN generate_series(1,10)')
race(1)
assert sql("SELECT count(*) FROM challenges WHERE phone LIKE '70000001%'") == '2'
sql("UPDATE sms_reservations SET reserved_at=now()-interval '11 minutes'")
assert request_code(3) == 200
race(4)
assert sql('SELECT count(*) FROM sms_reservations') == '14'
assert sql("SELECT count(*) FROM challenges WHERE phone LIKE '70000001%'") == '4'
sql("UPDATE sms_reservations SET reserved_at=now()-interval '25 hours'")
assert request_code(6) == 200
print('OK: phone cooldown, concurrent peer and global SMS budgets, rolling expiry')
