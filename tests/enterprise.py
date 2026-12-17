"""Exercise v0.3 enterprise features: RBAC, Email/VK/Yandex auth, Push/Email notifications, Redis cache, map settings, feed photo auto-import."""
import json
import os
import subprocess
import time
from contextlib import contextmanager

import requests

address = '127.0.0.1:' + os.getenv('TEST_PORT', '18218')
origin = 'http://' + address
database = f'takt_enterprise_{os.getpid()}'


@contextmanager
def demo(extra_env=None):
    env = dict(
        os.environ,
        BIND=address,
        PUBLIC_URL=origin,
        DEMO_MODE='true',
        DATABASE_URL='postgres:///' + database,
        SMS_PER_PEER_10M='20',
        SMS_DAILY_BUDGET='40',
    )
    if extra_env:
        env.update(extra_env)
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
            timeout=20,
        )
        if action in ('login', 'email_login', 'oauth_demo'):
            if response.status_code == 200:
                self.cookies = response.cookies.get_dict()
        assert response.status_code in (expected if isinstance(expected, tuple) else (expected,)), (
            action,
            response.status_code,
            response.text[:400],
        )
        return response.json()


def test_enterprise():
    # Start a temporary redis-server on 127.0.0.1:16379 if available
    redis_proc = None
    redis_env = {}
    try:
        redis_proc = subprocess.Popen(
            ['redis-server', '--port', '16379', '--save', '', '--appendonly', 'no', '--bind', '127.0.0.1'],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(0.5)
        redis_env['REDIS_URL'] = 'redis://127.0.0.1:16379'
    except FileNotFoundError:
        pass

    try:
        with demo(redis_env):
            admin = Client(1)
            moderator = Client(2)
            dealer = Client(3)

            # 1. Infra diagnostics (Redis + Search + Email + Push + OAuth)
            integ = admin.call('dashboard')['integrations']
            if redis_proc:
                assert integ['redis']['configured'] is True
                assert integ['redis']['connected'] is True, integ
            assert integ['search']['engine'] == 'postgres'
            assert integ['oauth']['vk_id'] is True
            assert integ['oauth']['yandex_id'] is True
            assert integ['oauth']['email_login'] is True

            # Verify search works smoothly with Redis cache enabled
            r1 = admin.call('search', category='cars', q='BMW')
            r2 = admin.call('search', category='cars', q='BMW')
            assert r1['count'] == r2['count']

            # 2. Custom RBAC roles CRUD & enforcement
            admin.call(
                'role',
                code='seo_writer',
                title='SEO-автор',
                permissions=['pages', 'ads'],
            )
            # Create a regular member and assign custom role seo_writer
            editor = Client('79994445566')
            editor.call('dashboard', expected=403)
            editor_uid = editor.call('init')['user']['id']
            admin.call('access', id=editor_uid, role='member', custom_role='seo_writer')
            # Re-login because access invalidates sessions
            editor = Client('79994445566')
            ed_dash = editor.call('dashboard')
            assert 'pages' in ed_dash and 'ads' in ed_dash
            assert 'payments' not in ed_dash and 'roles' not in ed_dash
            # Permitted action succeeds
            editor.call('page', slug='seo-guide', title='Гайд', body='Текст', menu=False, indexed=True)
            # Forbidden actions return 403
            editor.call('expense', expected=403, category='sms', title='Hack', amount=100)
            editor.call('role', expected=403, code='x', title='X', permissions=['finance'])
            editor.call('settings', expected=403, site_name='Hack', yandex_metrika_id='')
            admin.call('role_delete', code='seo_writer')

            # 3. Email OTP auth
            em_client = Client()
            em_code = em_client.call('email_code', email='Buyer.New@Example.RU')['demoCode']
            em_client.call('email_login', email='Buyer.New@Example.RU', code=em_code, name='Елена', consent=True)
            em_user = em_client.call('init')['user']
            assert em_user['email'] == 'buyer.new@example.ru'
            assert em_user['name'] == 'Елена'

            # 4. VK ID & Yandex ID demo OAuth flows
            vk_client = Client()
            assert vk_client.call('oauth_start', provider='vk')['demo'] is True
            vk_client.call('oauth_demo', provider='vk', external_id='vk-9911', name='Иван VK', consent=True)
            assert vk_client.call('init')['user']['name'] == 'Иван VK'

            ya_client = Client()
            assert ya_client.call('oauth_start', provider='yandex')['demo'] is True
            ya_client.call('oauth_demo', provider='yandex', external_id='ya-7722', name='Ольга YA', consent=True)
            assert ya_client.call('init')['user']['name'] == 'Ольга YA'

            # 5. Email & Web Push notification preferences + subscription + delivery log
            em_client.call('notify_prefs', email_alerts=True, push_alerts=True)
            em_client.call('push_subscribe', endpoint='https://push.example.test/sub/1', p256dh='key', auth='tok')
            em_listing = em_client.call(
                'save',
                category='cars',
                title='Geely Monjaro Demo',
                make='Geely',
                model='Monjaro',
                year=2024,
                km=100,
                price=3800000,
                city='Москва',
                status='pending',
                attrs={'Кузов': 'Кроссовер', 'Двигатель': 'Бензин', 'Коробка': 'Автомат'},
            )['id']
            moderator.call('transition', id=em_listing, status='published')
            nlog = em_client.call('notification_log')
            assert nlog['push_subscriptions'] == 1
            channels = {row['channel'] for row in nlog['items']}
            assert {'email', 'push'}.issubset(channels), nlog

            # 6. Map tile settings validation
            admin.call(
                'settings',
                expected=400,
                site_name='ТАКТ',
                yandex_metrika_id='',
                map_tile_url='http://insecure.example/{z}/{x}/{y}.png',
            )
            admin.call(
                'settings',
                site_name='ТАКТ',
                yandex_metrika_id='',
                support_email='',
                support_phone='',
                map_tile_url='https://tile.example.test/{z}/{x}/{y}.png',
                map_attribution='© Test Maps',
            )
            assert em_client.call('init')['settings']['map_tile_url'] == 'https://tile.example.test/{z}/{x}/{y}.png'

            # 7. Bulk automatic photo import from feed (with SSRF protection)
            firms = dealer.call('init')['firms']
            company_id = firms[0]['id']
            feed_payload = json.dumps([
                {
                    'external': 'photo-sync-1',
                    'category': 'cars',
                    'title': 'BMW Feed Photo Test',
                    'make': 'BMW',
                    'model': 'X5',
                    'year': 2022,
                    'km': 15000,
                    'price': 5500000,
                    'city': 'Москва',
                    'stock': 1,
                    'images': [
                        '/assets/cars/3.webp',
                        'http://127.0.0.1:8080/secret.jpg',
                    ],
                }
            ])
            imp = dealer.call('import', company=company_id, format='json', payload=feed_payload, sync=False)
            assert imp['count'] == 1, imp
            assert imp['photos_added'] == 1, imp
            assert len(imp['photo_errors']) == 1, imp
            office_items = dealer.call('office', company=company_id)['items']
            synced = next(i for i in office_items if i['external'] == 'photo-sync-1')
            assert len(synced['media']) == 1, synced

            # 7. Full multi-category catalog seed + manual CRUD + export/import (catalog & categories)
            dash_counts = admin.call('dashboard')['catalog_counts']
            for required_kind in ('car', 'motorcycle', 'moped', 'truck', 'van', 'bus', 'special', 'tire', 'wheel', 'part', 'water', 'service'):
                assert dash_counts.get(required_kind, 0) > 0, (required_kind, dash_counts)
            assert any(m['make'] == 'BBS' and m['model'] == 'LM' for m in admin.call('models', kind='wheel', q='BBS LM'))
            assert any(m['make'] == 'Michelin' for m in admin.call('models', kind='tire', q='Pilot Sport 5'))
            assert any(m['make'] == 'Brembo' for m in admin.call('models', kind='part', q='Brembo'))
            assert any(m['make'] == 'Волжанка' for m in admin.call('models', kind='water', q='Волжанка'))

            # Manual add + export (CSV/JSON/XML) + round-trip import + delete
            admin.call('model', kind='wheel', make='CustomForged', model='R21-Pro', aliases='Ковка 21', specs={'type': 'Кованый'})
            added = [m for m in admin.call('models', kind='wheel', q='CustomForged') if m['model'] == 'R21-Pro']
            assert len(added) == 1, added
            for fmt in ('csv', 'json', 'xml'):
                exp = admin.call('catalog_export', format=fmt, kind='wheel', q='CustomForged')
                assert exp['count'] >= 1 and 'CustomForged' in exp['content'], (fmt, exp)
                imp = admin.call('catalog_import', format=fmt, payload=exp['content'])
                assert imp['count'] >= 1, imp
            admin.call('model_delete', id=added[0]['id'])
            assert not [m for m in admin.call('models', kind='wheel', q='CustomForged') if m['model'] == 'R21-Pro']

            # Categories export & round-trip import
            cats_exp = admin.call('categories_export')
            assert cats_exp['count'] >= 8 and '"tires"' in cats_exp['content'], cats_exp
            cats_imp = admin.call('categories_import', payload=cats_exp['content'])
            assert cats_imp['count'] == cats_exp['count'], cats_imp

            # 8. Subcategory hierarchy & conditional field rules
            admin.call(
                'category',
                slug='electric-cars',
                parent_slug='cars',
                title='Электромобили',
                fields={'Батарея, кВтч': 'number', 'Зарядка': ['Быстрая DC', 'Обычная AC'], 'Разъём DC': ['CCS2', 'GB/T']},
                field_rules={'Разъём DC': {'field': 'Зарядка', 'in': ['Быстрая DC']}},
                active_limit=5,
                period_limit=10,
                vehicle=True,
                enabled=True,
            )
            cats_after = admin.call('init')['categories']
            ecat = next(c for c in cats_after if c['slug'] == 'electric-cars')
            assert ecat['parent_slug'] == 'cars' and 'Разъём DC' in ecat['field_rules'], ecat

            # 9. Extended fitment (year_from, year_to, engine, axle) + Russian vehicle versions (ru-market-2026-v1)
            vesta = [m for m in admin.call('models', kind='car', q='Vesta') if m['make'] == 'Lada']
            assert vesta, 'Lada Vesta must exist'
            vesta_vers = admin.call('versions', model_id=vesta[0]['id'])
            assert len(vesta_vers) >= 2 and any(v.get('details', {}).get('liters') == '1.6' and 'ВАЗ-21129' in v.get('details', {}).get('engine', '') for v in vesta_vers), vesta_vers
            haval_j = [m for m in admin.call('models', kind='car', q='Jolion') if m['make'] == 'Haval']
            assert haval_j and len(admin.call('versions', model_id=haval_j[0]['id'])) >= 1

            part_id = dealer.call(
                'save',
                company=company_id,
                category='parts',
                title='Тормозные колодки передние Vesta',
                make='TRW',
                model='GDB3332',
                price=4200,
                stock=5,
                city='Москва',
                status='pending',
                attrs={},
                fitment_details=[{
                    'model_id': vesta[0]['id'],
                    'version_id': vesta_vers[0]['id'],
                    'year_from': 2015,
                    'year_to': 2026,
                    'engine': '1.6 16V',
                    'axle': 'front',
                }],
            )['id']
            moderator.call('transition', id=part_id, status='published')
            comp = admin.call('compatibility', listing=part_id)
            assert len(comp) == 1 and comp[0]['axle'] == 'front' and comp[0]['year_from'] == 2015 and comp[0]['engine'] == '1.6 16V', comp
            # Verify extended fitment search filtering by axle & year
            fit_front = admin.call('search', fits=vesta[0]['id'], fits_axle='front', fits_year=2020)['items']
            assert any(i['id'] == part_id for i in fit_front), fit_front
            fit_rear = admin.call('search', fits=vesta[0]['id'], fits_axle='rear', fits_year=2020)['items']
            assert not any(i['id'] == part_id for i in fit_rear), fit_rear

            # 10. Companies map layer & multi-branch dealer networks
            dealer.call(
                'organization',
                company=company_id,
                name='Атлас Моторс Главный',
                address='Москва, Ленинградское ш., 10',
                lat=55.82,
                lon=37.49,
                branches_geo=[{'name': 'Филиал Юг', 'address': 'Москва, Варшавское ш., 50', 'lat': 55.66, 'lon': 37.62}],
            )
            map_orgs = admin.call('companies_map')
            assert any(o['company_id'] == company_id and not o['branch'] for o in map_orgs), map_orgs
            assert any(o['company_id'] == company_id and o['branch'] and 'Филиал Юг' in o['name'] for o in map_orgs), map_orgs

            # 11. PDF invoice & closing act + receivables + scheduled auto-renew tick
            inv = dealer.call('buy', request='22222222-3333-4444-5555-666666666666', product='business', company=company_id, annual=False)
            dealer.call('settle', id=inv['id'], success=True)
            pdf_resp = requests.get(f"{origin}/invoice/{inv['id']}/pdf", cookies=dealer.cookies, timeout=20)
            assert pdf_resp.status_code == 200 and 'application/pdf' in pdf_resp.headers.get('Content-Type', '')
            assert pdf_resp.content.startswith(b'%PDF-1.4') and pdf_resp.content.endswith(b'%%EOF\n')
            doc_resp = requests.get(f"{origin}/invoice/{inv['id']}/doc", cookies=dealer.cookies, timeout=20)
            assert doc_resp.status_code == 200 and 'Счёт на оплату' in doc_resp.text

            rec = admin.call('receivable', company=company_id, amount=15000, note='Акт №14 за размещение')
            assert rec['id'] > 0
            rec_paid = admin.call('receivable', id=rec['id'], pay_amount=15000)
            assert rec_paid['status'] == 'paid', rec_paid
            tick = admin.call('auto_renew_tick')
            assert 'checked' in tick and 'renewed' in tick, tick

            # 12. Orders delivery (CDEK / Russian Post / Boxberry), PVZ, tracking & commission
            pvz = em_client.call('pvz_points', city='Казань', provider='cdek')
            assert len(pvz) >= 1 and pvz[0]['provider'] == 'cdek', pvz
            ord_res = em_client.call(
                'order',
                listing=part_id,
                quantity=2,
                delivery_provider='cdek',
                pvz_code=pvz[0]['code'],
                pvz_address=pvz[0]['address'],
            )
            assert ord_res['delivery_cost'] == 350 and ord_res['commission_amount'] == int(4200 * 2 * 3 / 100), ord_res
            dealer.call('fulfill', id=ord_res['id'], update_tracking=True, tracking_number='CDEK-99887766')
            buyer_orders = em_client.call('orders')
            our_order = next(o for o in buyer_orders if o['id'] == ord_res['id'])
            assert our_order['tracking_number'] == 'CDEK-99887766' and our_order['pvz_code'] == pvz[0]['code'], our_order

            # 13. Anti-fraud listing/chat filter + durable background job queue
            em_client.call(
                'save',
                expected=400,
                category='services',
                title='Скрутка пробега быстро',
                description='Выезд по Москве',
                price=3000,
                city='Москва',
                status='pending',
            )
            job = admin.call(
                'job_enqueue',
                kind='catalog_import',
                payload={'format': 'json', 'payload': json.dumps([{'kind': 'part', 'make': 'AsyncBrand', 'model': 'Pad-X1'}])},
            )
            assert job['status'] == 'queued', job
            deadline = time.time() + 10
            done_job = None
            while time.time() < deadline:
                jobs_list = admin.call('jobs')
                found_j = next((j for j in jobs_list if j['id'] == job['id']), None)
                if found_j and found_j['status'] in ('done', 'failed'):
                    done_job = found_j
                    break
                time.sleep(0.4)
            assert done_job and done_job['status'] == 'done', done_job
            assert any(m['make'] == 'AsyncBrand' for m in admin.call('models', kind='part', q='AsyncBrand'))

            print('OK: v0.4 all enterprise + 7 engineering upgrades verified')
    finally:
        if redis_proc:
            redis_proc.terminate()
            redis_proc.wait(timeout=5)


if __name__ == '__main__':
    test_enterprise()
