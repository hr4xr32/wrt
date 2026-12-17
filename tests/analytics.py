"""Run HTTP and optional Chromium checks against a disposable PostgreSQL demo installation."""
import os
import re
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager

import requests


database = f'takt_test_analytics_{os.getpid()}'
address = '127.0.0.1:' + os.environ.get('TEST_PORT', '18214')
base = 'http://' + address
external = os.environ.get('TEST_URL')
if external:
    if not (re.fullmatch(r'postgres:///takt_test_[0-9]+', os.environ.get('DATABASE_URL', ''))
            and re.fullmatch(r'http://127\.0\.0\.1:[0-9]+', external)):
        raise RuntimeError('Expected a separate tests/run.sh demo database')
    database = os.environ['DATABASE_URL'].split('/')[-1]
    base = external


def sql(statement):
    return subprocess.check_output(
        ['psql', '-XAtq', '-v', 'ON_ERROR_STOP=1', database, '-c', statement], text=True
    ).strip()


@contextmanager
def demo():
    if external:
        if sql('SELECT demo FROM installation') != 't':
            raise RuntimeError('Not a demo database')
        yield
        return
    env = dict(os.environ, BIND=address, PUBLIC_URL=base, DATABASE_URL=f'postgres:///{database}',
               DEMO_MODE='true', SMS_PER_PEER_10M='12', SMS_DAILY_BUDGET='14')
    subprocess.run(['createdb', database], check=True)
    try:
        with subprocess.Popen([os.environ.get('BINARY', 'target/debug/takt')], env=env) as server:
            try:
                for _ in range(180):
                    if server.poll() is not None:
                        raise RuntimeError('Demo server exited')
                    try:
                        ready = requests.get(base + '/health', timeout=2).ok
                    except requests.ConnectionError:
                        ready = False
                    if ready:
                        assert sql('SELECT demo FROM installation') == 't'
                        yield
                        return
                    time.sleep(0.5)
                raise TimeoutError('Starting demo')
            finally:
                server.terminate()
    finally:
        subprocess.run(['dropdb', database], check=True)


class Client:
    def __init__(self, phone=None):
        self.http = requests.Session()
        self.http.headers['Origin'] = base
        if phone:
            code = self.call('code', phone=phone)['demoCode']
            self.call('login', phone=phone, code=code, name='Тест', consent=True)
            self.uid = self.call('init')['user']['id']

    def call(self, action, expected=200, **fields):
        reply = self.http.post(base + '/api/' + action, json=fields, timeout=15)
        assert reply.status_code == expected, (action, reply.status_code, reply.text[:200])
        return reply.json()


def denied(client, expected=403):
    for action in ['metrics', 'leads', 'lead_update']:
        client.call(action, expected, company=1, dialog=1, stage='lost')


def check_metrics(dealer, store, buyer):
    report = dealer.call('metrics', company=1, days=7)
    assert report['totals'] == {'views': 0, 'contacts': 0, 'chats': 0}
    assert len(report['daily']) == 7 and report['daily'][-2]['views'] is None
    for days in [0, 91, 'week']:
        dealer.call('metrics', 400, company=1, days=days)
    dealer.call('metrics', 400, company=1, offset=-1)
    sql("""BEGIN; UPDATE listings SET views=views+50,contacts=contacts+30 WHERE id=1; ROLLBACK;
           UPDATE listings SET views=views+4,contacts=contacts+2 WHERE id IN (1,2,10);
           UPDATE listings SET views=views-1,contacts=contacts+1 WHERE id=1;
           UPDATE listings SET views=views WHERE id=1;""")
    assert sql('SELECT count(*) FROM listing_daily') == '2'
    assert store.call('metrics', company=2)['totals'] == {'views': 4, 'contacts': 2, 'chats': 0}
    sql("""UPDATE analytics_start SET tracked_since=tracked_since-interval '2 days';
           UPDATE listing_daily SET day=day-1 WHERE company=1""")
    with ThreadPoolExecutor(max_workers=4) as pool:
        replies = list(pool.map(lambda _: requests.get(base + '/offer/1', timeout=10), range(6)))
    assert all(reply.ok for reply in replies)
    buyer.call('contact', id=3)
    report = dealer.call('metrics', company=1, days=3)
    assert report['totals'] == {'views': 10, 'contacts': 4, 'chats': 0}, report
    assert [row['views'] for row in report['daily']] == [0, 4, 6]
    assert [row['contacts'] for row in report['daily']] == [0, 3, 1]
    assert [row['listing'] for row in report['items']] == [1, 3]
    assert dealer.call('metrics', company=1, days=1)['totals']['views'] == 6
    assert dealer.call('metrics', company=1, offset=2)['items'] == []
    print('OK: transactional daily deltas, concurrent views, contacts, UTC periods, tenant totals')


def check_browser(dealer, support, dialog_id):
    from playwright.sync_api import sync_playwright

    with sync_playwright() as runner:
        browser = runner.chromium.launch(executable_path=os.environ.get('PLAYWRIGHT_CHROMIUM') or (None if os.path.exists(runner.chromium.executable_path) else shutil.which('chromium')), args=['--no-sandbox'])
        errors = []
        for actor, width in [(dealer, 1280), (dealer, 390), (support, 390)]:
            page = browser.new_page(viewport={'width': width, 'height': 900})
            page.set_default_timeout(6000)
            page.on('pageerror', lambda error: errors.append(str(error)))
            page.context.add_cookies([{'name': 'takt', 'value': actor.http.cookies['takt'], 'url': base}])
            page.goto(base + '/office?company=1&tab=insights')
            clients = page.locator('[data-clients]')
            edit = clients.locator(f'[data-edit="{dialog_id}"]')
            edit.wait_for()
            assert not page.locator('.insights img').count()
            assert page.evaluate('document.body.scrollWidth <= innerWidth + 1')
            if actor is dealer:
                page.click('[data-days="30"]')
                page.click('[data-measure=chats]')
                page.click('[data-report] summary')
                assert page.locator('[data-report] details tbody tr').count() == 30
                page.click('[data-listing="1"]')
                clients.locator('[data-clear]').click()
                clients.locator('[name=stage]').select_option('working')
                edit.wait_for()
            else:
                assert not page.locator('[data-report]').count()
                edit.click()
                page.select_option('#lead-editor [name=stage]', 'won')
                page.fill('#lead-editor [name=note]', 'Готово')
                page.click('#lead-editor button')
                clients.get_by_text('Готово', exact=True).wait_for()
            page.close()
        browser.close()
        assert not errors, errors
    print('OK: Chromium desktop/mobile, drill-down, filters, saving through support UI')


def check_leads(dealer, store, buyer, support, editor):
    dealer.call('member', company=1, phone='70000000006', access='support')
    dealer.call('member', company=1, phone='70000000007', access='editor')
    support.call('metrics', 403, company=1)
    assert not support.call('leads', company=1)['items']
    dialog_id = buyer.call('send', listing=1, body='В наличии?')['dialog']
    buyer.call('send', dialog=dialog_id, body='Когда можно посмотреть?')
    foreign = buyer.call('send', listing=10, body='Заказ')['dialog']
    private = store.call('send', listing=2, body='Цена?')['dialog']
    report = editor.call('metrics', company=1, days=1)
    assert report['totals']['chats'] == report['items'][0]['chats'] == 1
    sql(f"UPDATE messages SET sent=sent-interval '1 day' WHERE id=(SELECT min(id) FROM messages WHERE dialog={dialog_id})")
    assert dealer.call('metrics', company=1, days=1)['totals']['chats'] == 0
    assert dealer.call('metrics', company=1, days=2)['daily'][0]['chats'] == 1
    result = support.call('leads', company=1, stage='new', assignee=0)
    assert result['count'] == 1 and result['items'][0]['unread'] == 2
    assert result['items'][0]['dialog'] == dialog_id and result['items'][0]['version'] == 0
    assert 'phone' not in str(result) and 'body' not in str(result)
    assert {member['uid'] for member in result['team']} == {dealer.uid, support.uid, editor.uid}
    assert not dealer.call('leads', company=1, listing=10)['items']
    dealer.call('leads', 400, company=1, stage='unknown')
    fields = dict(company=1, dialog=dialog_id, stage='working', assignee=support.uid,
                  note='<img src="/bad"> Только для команды', version=0)
    for inaccessible in [foreign, private, -1]:
        dealer.call('lead_update', 404, **{**fields, 'dialog': inaccessible})
    for invalid in [{'assignee': store.uid}, {'stage': 'bad'}, {'version': 1},
                    {'assignee': 'bad'}, {'note': 'x' * 1001}, {'note': 3}, {'note': '\0'}]:
        dealer.call('lead_update', 400, **{**fields, **invalid})
    sql(f"UPDATE accounts SET blocked_until='infinity' WHERE id={support.uid}")
    dealer.call('lead_update', 400, **fields)
    assert support.uid not in {person['uid'] for person in dealer.call('leads', company=1)['team']}
    sql(f'UPDATE accounts SET blocked_until=NULL WHERE id={support.uid}')
    with ThreadPoolExecutor(max_workers=2) as pool:
        attempts = list(pool.map(lambda actor: actor.http.post(base + '/api/lead_update', json=fields,
                                                               timeout=10), [support, editor]))
    assert sorted(reply.status_code for reply in attempts) == [200, 400]
    editor.call('lead_update', 400, **fields)
    lead = dealer.call('leads', company=1, stage='working', assignee=support.uid)['items'][0]
    assert lead['note'] == fields['note'] and lead['version'] == 1
    assert not dealer.call('leads', company=1, stage='new')['count']
    assert not editor.call('leads', company=1, offset=1)['items']
    assert 'Только для команды' not in str(buyer.call('read', dialog=dialog_id))
    assert 'Только для команды' not in str(store.call('leads', company=2))
    assert sql("SELECT count(*) FROM audit WHERE action='lead_update'") == '1'
    editor.call('lead_update', company=1, dialog=dialog_id, stage='won', version=1)
    updated = dealer.call('leads', company=1, stage='won')['items'][0]
    assert updated['assignee'] == support.uid and updated['note'] == fields['note']
    dealer.call('lead_update', company=1, dialog=dialog_id, stage='working', version=2)
    if os.environ.get('BROWSER_TESTS') == 'true':
        check_browser(dealer, support, dialog_id)
    dealer.call('member', company=1, remove=support.uid)
    denied(support)
    assert dealer.call('leads', company=1)['items'][0]['assignee'] is None
    dealer.call('lead_update', 400, company=1, stage='new', dialog=dialog_id, assignee=support.uid)
    dealer.call('lead_update', company=1, stage='new', dialog=dialog_id, assignee=editor.uid)
    dealer.call('lead_update', company=1, stage='lost', dialog=dialog_id, assignee=None, note='')
    assert dealer.call('leads', company=1, stage='lost', assignee=0)['items'][0]['note'] == ''
    print('OK: first message, stages, notes, team, stale writes, foreign and private dialogs, revocation')


def main():
    with demo():
        denied(Client(), 401)
        admin, dealer, store, buyer, support, editor = [Client(f'7000000000{number}') for number in (1, 3, 4, 5, 6, 7)]
        for outsider in [admin, store, buyer]:
            denied(outsider)
        check_metrics(dealer, store, buyer)
        check_leads(dealer, store, buyer, support, editor)
        sql("UPDATE plans SET analytics=false WHERE code='business'")
        denied(dealer)
        sql("UPDATE plans SET analytics=true WHERE code='business'")
        for change in ["plan='start'", "plan='business',valid_until=now()-interval '1 day'",
                       "valid_until=now()+interval '1 day',enabled=false"]:
            sql(f'UPDATE companies SET {change} WHERE id=1')
            denied(dealer)
            denied(editor)
        print('OK: guests, non-members, disabled company, expired and restricted plans')


if __name__ == '__main__':
    main()
