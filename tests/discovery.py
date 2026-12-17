"""Exercise public price changes, compatibility and the outbox against disposable databases."""
import json
import os
import re
import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import requests

os.environ['TEST_PORT'] = os.getenv('DISCOVERY_PORT', '18220')
from enterprise import Client, database, demo, origin


def sql(statement):
    return subprocess.check_output(['psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', database, '-c', statement], text=True).strip()


def test_publication():
    with demo():
        buyer, seller, moderator = Client(5), Client(6), Client(2)
        buyer.call('push_subscribe', endpoint='https://push.example.test/device')
        buyer.call('mark', id=1, kind='favorite')
        sql("UPDATE listings SET price=8000000,status='draft' WHERE id=1")
        assert sql('SELECT count(*) FROM public_prices WHERE listing=1') == '1'
        sql("UPDATE listings SET price=8500000,status='published' WHERE id=1")
        sql('UPDATE listings SET price=price WHERE id=1')
        assert sql('SELECT count(*) FROM public_prices WHERE listing=1') == '2'
        offer = requests.get(origin + '/offer/1', timeout=5)
        assert offer.ok and 'История цены' in offer.text, offer.text[:120]
        entry = json.loads(re.search(r'id="payload">(.*?)</script>', offer.text)[1])['entry']
        assert [point['price'] for point in entry['prices']] == [8500000, 9450000]
        assert sum('Цена снизилась' in alert['body'] for alert in buyer.call('init')['alerts']) == 1
        assert len([row for row in buyer.call('notification_log')['items'] if row['channel']=='push']) == 1
        buyer.call('push_unsubscribe', endpoint='https://push.example.test/device')
        assert not buyer.call('notification_log')['push_subscriptions']
        buyer.call('mark', id=1, kind='favorite', remove=True)
        sql('UPDATE listings SET price=8000000 WHERE id=1')
        assert sum('Цена снизилась' in alert['body'] for alert in buyer.call('init')['alerts']) == 1
        sql("""INSERT INTO categories(slug,title,fields,active_limit,period_limit,parent_slug)
               VALUES ('first','Первый','{}',5,5,'cars'),('second','Второй','{}',5,5,'first');
               UPDATE listings SET category='second' WHERE id=2;""")
        assert buyer.call('search', id=2, category='cars', count_only=True) == {'count': 1}
        assert buyer.call('search', category='cars', min='3000000000')['count'] == 0
        vehicle = int(sql('SELECT model_id FROM fitment WHERE listing=10 LIMIT 1'))
        spec = dict(category='parts', fits=vehicle, fits_axle='front', fits_year='2019', fits_engine='2.0 TDI')
        buyer.call('subscribe', filters=spec)
        wrong = Client(7)
        wrong.call('subscribe', filters={**spec, 'fits_year':'2015'})
        product = dict(title='Новый комплект колодок',category='parts',city='Тула',price=5300,
                       fitment_details=[dict(model_id=vehicle,year_from=2017,year_to=2021,axle='all',engine='2.0 TDI')])
        listing = seller.call('save', **product)['id']
        moderator.call('transition', id=listing, status='published')
        assert any(row['link']==f'/offer/{listing}' for row in buyer.call('init')['alerts'])
        assert not wrong.call('init')['alerts']
        assert buyer.call('search', id=listing, **spec)['count'] == 1
        for field, value in [('fits_year',2015), ('fits_engine','1.8')]:
            assert not buyer.call('search', id=listing, **{**spec,field:value})['count']
        print('OK: price history, favorite alerts, nested categories, 64-bit prices, search and subscriptions')
        admin = Client(1)
        sql("UPDATE companies SET valid_until=now()+interval '2 hours',auto_renew=true WHERE id=1")
        with ThreadPoolExecutor(max_workers=2) as workers:
            results = list(workers.map(lambda _: admin.call('auto_renew_tick'), range(2)))
        assert sum(result['renewed'] for result in results) == 1, results
        assert sql('SELECT count(*) FROM renewal_cycles c JOIN payments p ON p.id=c.request AND p.company=c.company') == '1'
        print('OK: competing renewal workers claim one invoice per billing period')


class Gateway(BaseHTTPRequestHandler):
    events = []

    def do_POST(self):
        event = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.events.append((self.path, self.headers['Idempotency-Key'], event))
        status = 410 if self.path=='/push' else 503 if len(self.events)==1 else 204
        self.send_response(status)
        self.end_headers()


def wait_for(statement, value):
    for _ in range(50):
        if sql(statement) == value:
            return
        time.sleep(.25)
    raise AssertionError((statement,sql(statement),value))


def test_delivery():
    with ThreadingHTTPServer(('127.0.0.1',0), Gateway) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        address = f'http://127.0.0.1:{server.server_port}'
        with demo(dict(DEMO_MODE='false', PUBLIC_URL='https://market.example',ADMIN_PHONE='70000000001',
                       EMAIL_WEBHOOK_URL=address+'/email',PUSH_WEBHOOK_URL=address+'/push',
                       EMAIL_API_KEY='',PUSH_API_KEY='')):
            sql("""UPDATE accounts SET email='buyer@example.test' WHERE id=1;
                   INSERT INTO push_subscriptions(uid,endpoint) VALUES (1,'https://push.example.test/device');
                   INSERT INTO alerts(uid,body,link) VALUES (1,'Проверка','/account');""")
            wait_for("SELECT count(*) FROM notification_log WHERE last_http IN (410,503)", '2')
            assert sql('SELECT count(*) FROM push_subscriptions') == '0'
            sql("UPDATE notification_log SET next_attempt=now() WHERE status='queued'")
            wait_for("SELECT status FROM notification_log WHERE channel='email'", 'sent')
            assert len(Gateway.events)==3 and Gateway.events[0]==Gateway.events[2]
            assert Gateway.events[1][2]['payload']['body']=='Проверка'
            sql("""BEGIN; INSERT INTO alerts(uid,body,link) VALUES (1,'Отмена','/account');
                   UPDATE accounts SET email_alerts=false WHERE id=1; COMMIT;""")
            wait_for("SELECT status FROM notification_log WHERE body='Отмена'", 'cancelled')
            assert len(Gateway.events)==3
        server.shutdown()
        print('OK: loopback gateway, retry with stable key, expired device removal and opt-out')


if __name__ == '__main__':
    test_publication()
    test_delivery()
