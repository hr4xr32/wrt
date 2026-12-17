"""Exercise promo checkout and CMS against a separate disposable demo database."""
import os
import shutil
import subprocess
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from threading import Barrier

import requests


address = '127.0.0.1:' + os.getenv('TEST_PORT', '18212')
origin = 'http://' + address
database = f'takt_promos_{os.getpid()}'


@contextmanager
def demo():
    env = dict(os.environ, BIND=address, PUBLIC_URL=origin, DEMO_MODE='true',
               DATABASE_URL='postgres:///' + database, SMS_PER_PEER_10M='12', SMS_DAILY_BUDGET='14')
    subprocess.run(['createdb', database], check=True)
    try:
        with subprocess.Popen([os.getenv('BINARY', 'target/debug/takt')], env=env) as server:
            try:
                for attempt in range(90):
                    if server.poll() is not None:
                        raise RuntimeError('Server stopped')
                    try:
                        if requests.get(origin + '/health', timeout=2).ok:
                            break
                    except requests.ConnectionError:
                        pass
                    time.sleep(1)
                else:
                    raise RuntimeError('Server not ready')
                yield
            finally:
                server.terminate()
    finally:
        subprocess.run(['dropdb', database], check=True)


class Client:
    def __init__(self, number=None):
        self.cookies = {}
        if number:
            phone = f'7000000000{number}'
            code = self.call('code', phone=phone)['demoCode']
            self.call('login', phone=phone, code=code, consent=True)

    def call(self, action, expected=200, **fields):
        response = requests.post(origin + '/api/' + action, json=fields, headers={'Origin': origin},
                                 cookies=self.cookies, timeout=15)
        if action == 'login':
            self.cookies = response.cookies.get_dict()
        assert response.status_code in (expected if isinstance(expected, tuple) else (expected,)), (
            action, response.status_code, response.text[:350])
        return response.json()


def stamp(days):
    return (datetime.now(timezone.utc) + timedelta(days=days)).strftime('%Y-%m-%dT%H:%M:%SZ')


def campaign(code, **changes):
    return dict(dict(code=code, percent=25, scope='all', expires_at=stamp(7),
                     total_limit=10, per_user_limit=1), **changes)


def order(promo, product='pack', **fields):
    return dict(request=str(uuid.uuid4()), promo=promo, product=product, **fields)


def parallel(count, operation):
    barrier = Barrier(count)

    def run(index):
        barrier.wait(timeout=10)
        return operation(index)

    with ThreadPoolExecutor(count) as pool:
        return list(pool.map(run, range(count)))


def check_api(admin, moderator, dealer, buyer):
    def stats(code):
        return next(item for item in admin.call('dashboard')['promos'] if item['code'] == code)

    assert 'promos' not in moderator.call('dashboard')
    assert not admin.call('dashboard')['promos']
    for action in ['promo', 'promo_disable', 'promo_history']:
        for actor, expected in [(Client(), 401), (buyer, 403), (moderator, 403)]:
            actor.call(action, expected, **campaign('TEST'))
    for invalid in [dict(code='кириллица'), dict(code='a b'), dict(percent=0), dict(percent=100),
                    dict(scope='other'), dict(total_limit=0), dict(per_user_limit=11),
                    dict(starts_at=stamp(9)), dict(expires_at=stamp(-1)),
                    dict(expires_at='infinity'), dict(expires_at='2035-02-30T00:00:00Z')]:
        admin.call('promo', 400, **{**campaign('BAD'), **invalid})
    admin.call('promo', **campaign('LATER', starts_at=stamp(2)))
    for promo in ['LATER', 'MISSING', 123]:
        buyer.call('buy', 400, **order(promo))
    assert admin.call('promo', **campaign(' save-25 ', scope='services'))['code'] == 'SAVE-25'
    admin.call('promo', 400, **campaign('SAVE-25'))
    dealer.call('buy', 400, **order('SAVE-25', 'business', company=1))
    purchase = order(' save-25 ')
    quote = buyer.call('buy', **purchase, preview=True)
    assert (quote['base_amount'], quote['discount'], quote['amount']) == (1290, 322, 968)
    buyer.call('buy', 400, **purchase, expected_amount=969)
    assert not buyer.call('payments')['items'] and not stats('SAVE-25')['reserved']
    print('OK: CMS roles, canonical codes, dates, scope, preview and price change protection')

    invoices = parallel(8, lambda index: buyer.call('buy', **purchase, expected_amount=968, amount=1))
    invoice = invoices[0]
    assert all(item == invoice for item in invoices)
    assert invoice['amount'] == 968 and invoice['promo'] == 'SAVE-25'
    assert stats('SAVE-25')['reserved'] == 1 and len(buyer.call('payments')['items']) == 1
    dealer.call('buy', 404, **purchase)
    for changes in [dict(product='extra'), dict(promo=None), dict(promo='OTHER'),
                    dict(annual=True), dict(company=1), dict(listing=1)]:
        buyer.call('buy', 400, **{**purchase, **changes})
    buyer.call('buy', 400, **order('SAVE-25'))
    for attempt in range(2):
        admin.call('promo_disable', code='save-25')
    audit = admin.call('dashboard')['audit']
    assert [row['action'] for row in audit if row['subject'] == 'SAVE-25'] == ['promo_disable', 'promo']
    admin.call('promo', 400, **campaign('SAVE-25'))
    dealer.call('buy', 400, **order('SAVE-25'))
    pack = next(item for item in buyer.call('init')['services'] if item['code'] == 'pack')
    admin.call('service', **{**pack, 'price': 1500})
    assert buyer.call('buy', **{**purchase, 'promo': 'SAVE-25'}) == invoice
    admin.call('service', **pack)
    parallel(4, lambda index: buyer.call('settle', id=invoice['id'], success=True))
    assert buyer.call('payments')['credits']['pack'] == 5
    assert buyer.call('buy', **purchase)['state'] == 'paid'
    assert admin.call('dashboard')['finance']['services'] == 968
    assert admin.call('refund', id=invoice['id'])['amount'] == 968
    assert buyer.call('settle', id=invoice['id'], retry=True)['state'] == 'refunded'
    assert admin.call('dashboard')['finance']['refunds'] == 968
    assert stats('SAVE-25')['used'] == 1 and stats('SAVE-25')['reserved'] == 0
    assert admin.call('promo_history', code='save-25')[0]['state'] == 'refunded'
    print('OK: concurrent UUID retries, conflicts, disable, audit, activation and refund at net price')

    admin.call('promo', **campaign('PERSONAL'))
    attempts = parallel(6, lambda index: buyer.call('buy', (200, 400), **order('PERSONAL')))
    assert sum('id' in item for item in attempts) == 1
    dealer.call('buy', **order('PERSONAL', 'boost', listing=1))
    assert stats('PERSONAL')['reserved'] == 2
    admin.call('promo', **campaign('LAST', total_limit=1))
    actors = [buyer, dealer]
    attempts = parallel(8, lambda index: actors[index % 2].call('buy', (200, 400), **order('LAST')))
    winners = [(actors[index % 2], item) for index, item in enumerate(attempts) if 'id' in item]
    assert len(winners) == 1
    actor, item = winners[0]
    actor.call('settle', id=item['id'], success=False)
    assert actor.call('buy', request=item['id'], product='pack', promo='LAST')['state'] == 'failed'
    buyer.call('buy', **order('LAST'))
    assert stats('LAST')['reserved'] == 1 and len(admin.call('promo_history', code='LAST')) == 2
    print('OK: per-user and global races, rejected payment releases exactly one reservation')

    admin.call('promo', **campaign('YEAR', scope='plans', percent=10, per_user_limit=2))
    buyer.call('buy', 400, **order('YEAR'))
    annual = order('YEAR', 'business', company=1, annual=True)
    plan = dealer.call('buy', **annual)
    assert (plan['base_amount'], plan['discount'], plan['amount']) == (59900, 5990, 53910)
    dealer.call('buy', 400, **{**annual, 'annual': False})
    subprocess.run(['psql', '-X', database, '-v', 'ON_ERROR_STOP=1', '-c',
                    "UPDATE promos SET starts_at=now()-interval '2 days', "
                    "expires_at=now()-interval '1 day' WHERE code='YEAR'"], check=True)
    dealer.call('buy', 400, **order('YEAR', 'business', company=1))
    assert dealer.call('buy', **annual) == plan
    admin.call('company_status', id=1, enabled=False)
    held = dealer.call('settle', id=plan['id'], success=True)
    assert held['issue'] and admin.call('dashboard')['finance']['held'] == 53910
    admin.call('company_status', id=1, enabled=True)
    for attempt in range(2):
        applied = dealer.call('settle', id=plan['id'], retry=True)
        assert not applied['issue'] and applied['settled'] == held['settled']
    assert stats('YEAR')['used'] == 1
    assert admin.call('dashboard')['finance']['subscriptions'] == 53910
    assert subprocess.check_output(['psql', '-XAt', database, '-c',
        'SELECT count(*)=1 AND sum(value_rub)=53910 FROM subscription_terms WHERE company=1']).strip() == b't'
    print('OK: annual rate, expiry, immutable invoice and net subscription value')


def check_browser(admin, buyer, dealer):
    from playwright.sync_api import sync_playwright

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=os.environ.get('PLAYWRIGHT_CHROMIUM') or (None if os.path.exists(playwright.chromium.executable_path) else shutil.which('chromium')), args=['--no-sandbox'])
        errors = []

        def visit(actor, path):
            page = browser.new_page(viewport={'width': 390, 'height': 844})
            page.set_default_timeout(6000)
            page.on('pageerror', lambda error: errors.append(str(error)))
            page.context.add_cookies([dict(name=name, value=value, url=origin)
                                      for name, value in actor.cookies.items()])
            page.goto(origin + path)
            return page

        cms = visit(admin, '/admin?tab=promos')
        cms.click('#new-promo')
        cms.fill('#issue-promo [name=code]', 'mobile')
        cms.fill('#issue-promo [name=expires_at]', stamp(5)[:16])
        cms.click('#issue-promo button')
        cms.wait_for_selector('[data-history=MOBILE]')
        for actor, path, selector, final in [(buyer, '/billing', '[data-buy=pack]', '1161'),
                (dealer, '/billing?company=1', '[data-buy=business][data-annual]', '53910')]:
            page = visit(actor, path)
            page.fill('[name=promo]', 'Mobile')
            page.click(selector)
            for panel in ['#confirm-price', 'dialog[open]']:
                if panel == 'dialog[open]':
                    page.click('#confirm-price button')
                    page.wait_for_selector('#success')
                assert 'MOBILE' in page.inner_text(panel)
                assert final + '₽' == ''.join(page.inner_text(panel + ' .metric').split())
            page.click('#success')
            page.locator('.item').filter(has_text='MOBILE').filter(has_text='Оплачено').first.wait_for()
            assert page.evaluate('document.body.scrollWidth <= innerWidth + 2')
        cms.click('[data-history=MOBILE]')
        cms.locator('dialog .item').nth(1).wait_for()
        assert not errors and cms.evaluate('document.body.scrollWidth <= innerWidth + 2')
        cms.click('dialog .close')
        cms.click('[data-disable-promo=MOBILE]')
        cms.click('#disable-promo')
        cms.locator('.item').filter(has_text='MOBILE').filter(has_text='Выключен').wait_for()
        browser.close()
    print('OK: mobile Chromium CMS issue, service and plan payments, history and disable')


if __name__ == '__main__':
    with demo():
        admin, moderator, dealer, buyer = [Client(number) for number in (1, 2, 3, 5)]
        check_api(admin, moderator, dealer, buyer)
        if os.getenv('BROWSER_TESTS') == 'true':
            check_browser(admin, buyer, dealer)
