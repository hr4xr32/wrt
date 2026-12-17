"""Exercise v0.2 platform growth features against a separate disposable demo database."""
import os
import subprocess
import time
import uuid
from contextlib import contextmanager

import requests

address = '127.0.0.1:' + os.getenv('TEST_PORT', '18215')
origin = 'http://' + address
database = f'takt_growth_{os.getpid()}'


@contextmanager
def demo():
    env = dict(
        os.environ,
        BIND=address,
        PUBLIC_URL=origin,
        DEMO_MODE='true',
        DATABASE_URL='postgres:///' + database,
        SMS_PER_PEER_10M='12',
        SMS_DAILY_BUDGET='20',
    )
    subprocess.run(['createdb', database], check=True)
    try:
        with subprocess.Popen([os.getenv('BINARY', 'target/debug/takt')], env=env) as server:
            try:
                for _ in range(90):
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
            phone = number if isinstance(number, str) else f'7000000000{number}'
            code = self.call('code', phone=phone)['demoCode']
            self.call('login', phone=phone, code=code, consent=True)

    def call(self, action, expected=200, **fields):
        response = requests.post(
            origin + '/api/' + action,
            json=fields,
            headers={'Origin': origin},
            cookies=self.cookies,
            timeout=15,
        )
        if action == 'login':
            self.cookies = response.cookies.get_dict()
        assert response.status_code in (expected if isinstance(expected, tuple) else (expected,)), (
            action,
            response.status_code,
            response.text[:350],
        )
        return response.json()


def test_growth():
    with demo():
        admin = Client(1)
        moderator = Client(2)
        dealer = Client(3)
        seller = Client('79991112233')

        # 1. Expanded local catalog (Russian, Chinese, Special, Moto)
        for query_term, expected_make in [
            ('Granta', 'Lada'),
            ('Jolion', 'Haval'),
            ('Monjaro', 'Geely'),
            ('Б10М', 'ЧТЗ'),
            ('CFORCE', 'CFMOTO'),
        ]:
            found = seller.call('models', q=query_term)
            assert any(m['make'] == expected_make for m in found), (query_term, found)

        # 2. Listing clone (clears VIN, creates draft, enforces ownership)
        created = seller.call(
            'save',
            category='cars',
            title='Lada Vesta NG 2024',
            make='Lada',
            model='Vesta',
            year=2024,
            km=12000,
            vin='XTA218000R0123456',
            price=1650000,
            city='Москва',
            lat=55.80,
            lon=37.65,
            status='pending',
            attrs={'Кузов': 'Седан', 'Двигатель': 'Бензин', 'Коробка': 'Механика'},
        )
        listing_id = created['id']
        dealer.call('clone', expected=403, id=listing_id)
        cloned_id = seller.call('clone', id=listing_id)['id']
        assert cloned_id != listing_id
        mine = seller.call('mine')
        cloned = next(item for item in mine if item['id'] == cloned_id)
        assert cloned['status'] == 'draft'
        assert cloned['vin'] == ''
        assert cloned['title'] == 'Lada Vesta NG 2024'

        # 3. Radius-aware saved search alerts
        dealer.call(
            'subscribe',
            filters={'category': 'cars', 'lat': 55.75, 'lon': 37.61, 'radius': 50},
        )
        far_listing = seller.call(
            'save',
            category='cars',
            title='Far Away Car SPB',
            make='Haval',
            model='Jolion',
            year=2023,
            km=5000,
            price=2100000,
            city='Санкт-Петербург',
            lat=59.93,
            lon=30.33,
            status='pending',
            attrs={'Кузов': 'Кроссовер', 'Двигатель': 'Бензин', 'Коробка': 'Робот'},
        )['id']
        moderator.call('transition', id=far_listing, status='published')
        alerts_after_far = dealer.call('init')['alerts']
        assert not any('Far Away Car SPB' in a['body'] for a in alerts_after_far), alerts_after_far

        moderator.call('transition', id=listing_id, status='published')
        alerts_after_near = dealer.call('init')['alerts']
        assert any('Lada Vesta NG 2024' in a['body'] for a in alerts_after_near), alerts_after_near

        # 4. Paid highlight service + extra_pack purchase & demo refund
        hl_inv = seller.call('buy', request=str(uuid.uuid4()), product='highlight', listing=listing_id)
        assert hl_inv['amount'] == 290
        hl_done = seller.call('settle', id=hl_inv['id'], success=True)
        assert hl_done['state'] == 'paid' and hl_done['issue'] == ''
        found_hl = seller.call('search', category='cars', q='Lada Vesta NG 2024')['items']
        assert any(i['id'] == listing_id and i['highlighted'] is True for i in found_hl), found_hl
        ssr_html = requests.get(origin + f'/offer/{listing_id}', timeout=10).text
        assert 'Выделенное объявление' in ssr_html

        ep_inv = seller.call('buy', request=str(uuid.uuid4()), product='extra_pack')
        assert ep_inv['amount'] == 1990
        seller.call('settle', id=ep_inv['id'], success=True)
        credits_after = seller.call('payments')['credits']
        assert credits_after['extra'] == 5, credits_after
        admin.call('refund', id=ep_inv['id'])
        credits_refunded = seller.call('payments')['credits']
        assert credits_refunded['extra'] == 0, credits_refunded

        # 5. Company auto_renew consent + 152-FZ personal data export
        dealer_firms = dealer.call('payments')['firms']
        assert len(dealer_firms) >= 1
        firm_id = dealer_firms[0]['id']
        seller.call('auto_renew', expected=403, company=firm_id, enabled=True)
        dealer.call('auto_renew', company=firm_id, enabled=True)
        assert dealer.call('payments')['firms'][0]['auto_renew'] is True

        dealer.call('profile', name='Дилер Тест', email='dealer@takt.test', marketing=True)
        bundle = dealer.call('export_data')
        assert bundle['profile']['email'] == 'dealer@takt.test'
        consent_kinds = {c['kind'] for c in bundle['consents']}
        assert {'pdn', 'marketing', 'auto_renew'}.issubset(consent_kinds), consent_kinds

        # 6. Ad placement, impressions and click tracking
        admin.call(
            'ad',
            title='Партнёрское КАСКО',
            sponsor='ООО СтрахТест',
            erid='2VtzquTest123',
            url='https://example.com/kasko',
            placement='home_banner',
            active=True,
        )
        init_ads = seller.call('init')['ads']
        ad = next(a for a in init_ads if a['erid'] == '2VtzquTest123')
        assert ad['placement'] == 'home_banner'
        assert ad['impressions'] >= 1
        click_resp = requests.get(origin + f"/ad/{ad['id']}", allow_redirects=False, timeout=10)
        assert click_resp.status_code == 302
        assert click_resp.headers['location'] == 'https://example.com/kasko'
        dash_ad = next(a for a in admin.call('dashboard')['ads'] if a['id'] == ad['id'])
        assert dash_ad['clicks'] == 1
        admin.call(
            'ad',
            id=ad['id'],
            title=ad['title'],
            sponsor=ad['sponsor'],
            erid=ad['erid'],
            url=ad['url'],
            placement='home_banner',
            active=False,
        )
        assert requests.get(origin + f"/ad/{ad['id']}", allow_redirects=False, timeout=10).status_code == 404

        # 7. Integration expenses, net_profit and CSV finance export
        moderator.call('expense', expected=403, category='sms', title='SMS.RU', amount=500)
        moderator.call('finance_export', expected=403)
        exp_id = admin.call('expense', category='sms', title='SMS.RU май', amount=1500)['id']
        dash = admin.call('dashboard')
        assert dash['finance']['expenses'] == 1500
        assert dash['finance']['net_profit'] == dash['finance']['revenue'] - dash['finance']['refunds'] - 1500
        csv_text = admin.call('finance_export')['csv']
        assert 'SMS.RU май' in csv_text and 'highlight' in csv_text
        admin.call('expense', id=exp_id, delete=True)
        assert admin.call('dashboard')['finance']['expenses'] == 0

        # 8. CMS Settings (site_name + Yandex Metrika validation + SSR) & integration status
        admin.call(
            'settings',
            expected=400,
            site_name='ТАКТ',
            yandex_metrika_id='123<script>',
            support_email='',
            support_phone='',
        )
        admin.call(
            'settings',
            site_name='ТАКТ Авто',
            yandex_metrika_id='98765432',
            support_email='support@takt.test',
            support_phone='+7 800 555-35-35',
        )
        home_html = requests.get(origin + '/', timeout=10).text
        assert 'ТАКТ Авто' in home_html
        assert '<meta name="yandex-metrika" content="98765432">' in home_html
        assert 'https://mc.yandex.ru/watch/98765432' in home_html
        integ = admin.call('dashboard')['integrations']
        assert integ['payment']['active'] == 'demo'
        assert integ['sms']['active'] == 'demo'
        assert integ['geo']['active'] == 'demo'

        print('OK: v0.2 catalog, clone, radius alerts, highlight/extra_pack, auto_renew, 152-FZ export, ad analytics, expenses CSV and CMS settings')


if __name__ == '__main__':
    test_growth()
