"""Exercise the owner API and real scheduler on tests/run.sh's disposable demo database."""
import os
import re
import shutil
import subprocess
import time

import requests

base = os.environ['TEST_URL']
database = os.environ['DATABASE_URL']
if not re.fullmatch(r'postgres:///takt_test_\d+', database) or os.environ.get('DEMO_MODE') != 'true':
    raise RuntimeError('Requires a disposable demo database')


def sql(statement):
    return subprocess.check_output(['psql', database, '-XAtq', '-v', 'ON_ERROR_STOP=1', '-c', statement], text=True).strip()


class Owner:
    def __init__(self, company, phone):
        self.company = company
        self.http = requests.Session()
        self.http.headers['Origin'] = base
        code = self.call('code', phone=phone)['demoCode']
        self.call('login', phone=phone, code=code, consent=True, name='Тест')

    def call(self, action, expected=200, **fields):
        if action not in ('code', 'login'):
            fields.setdefault('company', self.company)
        response = self.http.post(base+'/api/'+action, json=fields, timeout=10)
        assert response.status_code == expected, (action, response.status_code, response.text[:250])
        return response.json()

    def wait(self, previous=0):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            state = self.call('sync_status')
            if state['reports'] and state['reports'][0]['id'] > previous:
                return state['reports'][0]
            time.sleep(0.15)
        raise AssertionError(state)


dealer = Owner(1, '70000000003')
shop = Owner(2, '70000000004')
shop.call('sync_status', 403, company=1)
for access in ('editor', 'support'):
    dealer.call('member', phone='70000000004', access=access)
    for operation in ('sync_status', 'sync_save', 'sync_run', 'sync_stop'):
        shop.call(operation, 403, company=1)
dealer.call('member', remove=4)
for minutes in (0, 4, 1441):
    dealer.call('sync_save', 400, source='demo-dealer', minutes=minutes)
dealer.call('sync_save', 400, source='demo-shop', minutes=5)
dealer.call('sync_save', 400, source='https://example.org', minutes=5)
dealer.call('sync_save', 400, source='demo-dealer', minutes=5, url='https://example.org')
dealer.call('sync_save', 400, source='demo-dealer', minutes=5, sync='on')
status = dealer.call('sync_status')
assert status['allowed'] and status['demo'] and all(set(item) == {'id', 'format'} for item in status['sources'])
print('OK: company-scoped sources, owner-only controls and input validation')

schedule = dealer.call('sync_save', source='demo-dealer', minutes=5)['schedule']
assert schedule['enabled'] and not schedule['sync'] and schedule['next_run']
dealer.call('sync_run')
first = dealer.wait()
assert first['report'] == {'manual': True, 'count': 1, 'unchanged': 0, 'archived': 0}, first
dealer.call('retry', 404, id=first['id'])
dealer_item = "SELECT id FROM listings WHERE company=1 AND external='demo-auto'"
assert sql(f"SELECT status FROM listings WHERE id=({dealer_item})") == 'pending'
sql("UPDATE inventory_sync SET next_run=now(),ticket=gen_random_uuid(),lease_until=now()-interval '1 second' WHERE company=1")
second = dealer.wait(first['id'])
assert not second['report']['manual'] and second['report']['unchanged'] == 1
assert sql(f'SELECT count(*) FROM revisions WHERE listing=({dealer_item})') == '1'
assert sql("SELECT next_run>now()+interval '4 minutes' FROM inventory_sync WHERE company=1") == 't'
sql("UPDATE inventory_sync SET ticket=gen_random_uuid(),lease_until=now()+interval '1 minute' WHERE company=1")
dealer.call('sync_run', 400)
stopped = dealer.call('sync_stop')['schedule']
assert not stopped['enabled'] and not stopped['running'] and stopped['next_run'] is None
dealer.call('sync_run')
assert dealer.wait(second['id'])['report']['manual']
assert dealer.call('sync_status')['schedule']['next_run'] is None
print('OK: manual, expired lease recovery, automatic repeat, unchanged moderation, stop and one-shot')

item = 'external,category,title,city,price,stock\nmanual-part,parts,Фильтр,Казань,250,3'
assert shop.call('import', format='csv', payload=item)['count'] == 1
shop.call('sync_save', source='demo-error', minutes=15, sync=True)
shop.call('sync_run')
failed = shop.wait()
assert failed['report']['count'] == 0 and 'Строка 2' in failed['report']['error'], failed
assert sql("SELECT count(*) FROM listings WHERE external='demo-rollback'") == '0'
assert sql("SELECT status FROM listings WHERE company=2 AND external='manual-part'") == 'pending'
shop.call('sync_save', source='demo-shop', minutes=10, sync=True)
shop.call('sync_run')
full = shop.wait(failed['id'])
assert full['report']['archived'] >= 1
assert sql("SELECT status FROM listings WHERE company=2 AND external='manual-part'") == 'archived'
assert sql(f"SELECT status FROM listings WHERE id=({dealer_item})") == 'pending'
assert sql("SELECT stock FROM listings WHERE company=2 AND external='demo-part'") == '12'
print('OK: transaction rollback, full snapshot, scoped archive and shop stock')

moderator = Owner(2, '70000000002')
part = int(sql("SELECT id FROM listings WHERE company=2 AND external='demo-part'"))
moderator.call('transition', id=part, status='published')
dealer.call('order', listing=part, quantity=2)
shop.call('sync_run')
reserved = shop.wait(full['id'])
assert reserved['report']['unchanged'] == 1
assert sql(f'SELECT stock,status FROM listings WHERE id={part}') == '10|published'
order = next(row for row in shop.call('orders') if row['listing'] == part)
shop.call('fulfill', id=order['id'], cancel=True)
edited = item.replace('manual-part', 'demo-part')
assert shop.call('import', format='csv', payload=edited)['count'] == 1
moderator.call('transition', id=part, status='published')
dealer.call('order', listing=part, quantity=1)
shop.call('sync_run')
conflict = shop.wait(reserved['id'])
assert 'заказ' in conflict['report']['error']
assert sql(f'SELECT stock,status FROM listings WHERE id={part}') == '2|published'
order = next(row for row in shop.call('orders') if row['listing'] == part and row['status'] == 'new')
shop.call('fulfill', id=order['id'], cancel=True)
shop.call('sync_run')
updated = shop.wait(conflict['id'])
assert sql(f'SELECT stock,status FROM listings WHERE id={part}') == '12|pending'
print('OK: repeat and conflict preserve reservations; changes after cancellation use moderation')

sql("UPDATE companies SET plan='start' WHERE id=2; UPDATE inventory_sync SET next_run=now() WHERE company=2")
paused = shop.wait(updated['id'])
assert 'тариф' in paused['report']['error'] and not shop.call('sync_status')['schedule']['enabled']
shop.call('sync_run', 400)
shop.call('sync_save', 400, source='demo-shop', minutes=60)
shop.call('sync_stop')
sql("UPDATE companies SET plan='shop' WHERE id=2")
shop.call('sync_save', source='demo-shop', minutes=15)
sql("UPDATE accounts SET blocked_until='infinity' WHERE id=4; UPDATE inventory_sync SET next_run=now() WHERE company=2")
try:
    deadline = time.monotonic() + 10
    while sql('SELECT enabled FROM inventory_sync WHERE company=2') == 't':
        assert time.monotonic() < deadline
        time.sleep(0.2)
finally:
    sql('UPDATE accounts SET blocked_until=NULL WHERE id=4')
assert shop.wait(paused['id'])['report']['error']
print('OK: plan and owner access rechecked by worker; automatic pause')

if os.getenv('BROWSER_TESTS') == 'true':
    from playwright.sync_api import sync_playwright

    with sync_playwright() as runner:
        browser = runner.chromium.launch(executable_path=os.environ.get('PLAYWRIGHT_CHROMIUM') or (None if os.path.exists(runner.chromium.executable_path) else shutil.which('chromium')), args=['--no-sandbox'])
        page = browser.new_page(viewport={'width': 390, 'height': 844})
        page.set_default_timeout(10000)
        page.goto(base+'/account')
        page.fill('#login [name=phone]', '70000000003')
        page.click('#login .accent')
        page.check('#verify [name=consent]')
        page.click('#verify button')
        page.wait_for_selector('#content')
        page.goto(base+'/office?company=1&tab=feed')
        panel = page.locator('#sync-panel')
        panel.locator('[name=minutes]').fill('12')
        panel.locator('[data-sync-form] button').click()
        panel.get_by_text('Следующая загрузка:', exact=False).wait_for()
        old_count = panel.locator('.item').count()
        panel.locator('[data-run]').click()
        panel.locator('.item').nth(old_count).wait_for()
        panel.locator('[data-stop]').click()
        panel.get_by_text('Расписание выключено').wait_for()
        assert page.evaluate('document.body.scrollWidth <= innerWidth+2')
        browser.close()
    print('OK: mobile panel, save, run, refreshed reports and stop')
