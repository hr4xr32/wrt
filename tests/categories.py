"""Exercise category mutations, publication, fitment and stock in a disposable PostgreSQL database."""
import json
import os
import subprocess
from concurrent.futures import ThreadPoolExecutor
from html import unescape

import requests

os.environ['TEST_PORT'] = os.getenv('CATEGORIES_PORT', '18221')
from enterprise import Client, database, demo, origin


def sql(statement):
    return subprocess.check_output(['psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', database, '-c', statement], text=True).strip()


def node(slug, parent, **options):
    return dict(slug=slug, parent_slug=parent, title=slug, fields={}, enabled=True,
                active_limit=10, period_limit=20) | options


def test_tree(admin):
    group = node('wheels', 'tires', fields={'Материал': 'text'})
    child = node('rims', 'wheels', fields={'Материал': ['Сталь', 'Сплав']})
    leaf = node('alloy', 'rims')
    batch = [leaf, child, group, node('repair', 'services')]
    assert admin.call('categories_import', payload=json.dumps(batch))['count'] == 4
    cat = next(item for item in admin.call('init')['categories'] if item['slug'] == 'alloy')
    assert cat['path'] == ['tires', 'wheels', 'rims', 'alloy'] and cat['root_slug'] == 'tires'
    assert cat['fields']['Материал'] == ['Сталь', 'Сплав'] and 'Диски' in cat['fields']['Вид']
    assert cat['field_rules']['PCD']['field'] == 'Вид'
    previous = admin.call('categories_export')['content']
    for parent in ['wheels', 'rims', 'alloy', 'unknown']:
        admin.call('category', expected=400, **node('wheels', parent))
    for rows in [[node('wheels', 'alloy')], [leaf, leaf], [node('lost', 'missing')],
                 [node('x', 'y'), node('y', 'z'), node('z', 'x')]]:
        admin.call('categories_import', expected=400, payload=json.dumps([node('first', 'parts'), *rows]))
    assert previous == admin.call('categories_export')['content']
    admin.call('categories_import', payload=json.dumps(list(reversed(json.loads(previous)))))
    for slug in ['left', 'right']:
        admin.call('category', **node(slug, 'parts'))

    def move(pair):
        return admin.call('category', expected=(200, 400), **node(*pair)).get('ok', False)

    with ThreadPoolExecutor(max_workers=2) as workers:
        assert sum(workers.map(move, [('left', 'right'), ('right', 'left')])) == 1
    print('OK: unordered category import, field overrides, cycle prevention, rollback and concurrent moves')


def test_product(admin):
    seller, buyer, moderator = Client(6), Client(5), Client(2)
    model = int(sql('SELECT model_id FROM fitment WHERE listing=10 LIMIT 1'))
    product = dict(category='alloy', title='Диски для автомобиля', city='Омск', stock=3, price=12000,
                   attrs={'Вид': 'Диски', 'Материал': 'Сплав'})
    detail = dict(model_id=model, year_from=2018, year_to=2022, axle='rear', engine='2.0')
    listing = seller.call('save', **product, fitment_details=[detail])['id']
    for kind, family in [('Диски', 'rim'), ('Комплект', 'wheel'), ('Шины', 'tire')]:
        product['attrs']['Вид'] = kind
        seller.call('save', id=listing, **product)
        fit = seller.call('compatibility', listing=listing)[0]
        assert fit['family'] == family and fit['axle'] == 'rear' and fit['year_to'] == 2022
    copy = seller.call('clone', id=listing)['id']
    assert seller.call('compatibility', listing=copy) == [fit]
    filters = dict(category='tires', fits=model, fits_year=2021, fits_axle='rear', fits_engine='2.0')
    buyer.call('subscribe', filters=filters)
    moderator.call('transition', id=listing, status='published')
    assert any(alert['link'] == f'/offer/{listing}' for alert in buyer.call('init')['alerts'])
    for category in ('tires', 'wheels', 'rims', 'alloy'):
        assert buyer.call('search', id=listing, **(filters | {'category': category}))['count'] == 1
    assert not buyer.call('search', id=listing, **(filters | {'fits_axle': 'front'}))['count']
    assert 'href="/category/rims"' in unescape(requests.get(origin + '/category/alloy', timeout=5).text)
    assert 'href="/category/wheels"' in unescape(requests.get(origin + f'/offer/{listing}', timeout=5).text)
    order = buyer.call('order', listing=listing, quantity=2)
    assert sql(f'SELECT stock FROM listings WHERE id={listing}') == '1'
    buyer.call('order', expected=400, listing=listing, quantity=2)
    buyer.call('fulfill', id=order['id'], cancel=True)
    assert sql(f'SELECT stock FROM listings WHERE id={listing}') == '3'
    admin.call('category', expected=400, **node('wheels', 'parts'))
    admin.call('category', **node('rims', 'wheels', enabled=False))
    assert not any(cat['slug']=='alloy' for cat in buyer.call('init')['categories'])
    assert not buyer.call('search', id=listing)['count']
    assert requests.get(origin + '/category/alloy', timeout=5).status_code == 404
    assert requests.get(origin + f'/offer/{listing}', timeout=5).status_code == 404
    buyer.call('order', expected=400, listing=listing, quantity=1)
    seller.call('save', expected=400, **product)
    admin.call('category', **node('rims', 'wheels'))
    assert buyer.call('search', id=listing)['count'] == 1
    for category, family in [('brake-pads', 'part'), ('summer-tires', 'tire'), ('repair', None)]:
        seller.call('save', id=copy, **(product | dict(category=category, attrs={}, fits=[model])))
        assert [row['family'] for row in seller.call('compatibility', listing=copy)] == ([family] if family else [])
    moderator.call('transition', id=copy, status='published')
    buyer.call('order', expected=400, listing=copy, quantity=1, root_slug='parts')
    print('OK: nested product types, fitting, clone, alerts, reservation, cancellation and hidden branches')


def test_forms(admin):
    seller, moderator = Client(9), Client(2)
    choices = dict(choices=True, root='cars', category='cars')
    directory = seller.call('models',directory=True,**choices)
    assert directory['complete'] and 'M5' in directory['brands']['BMW']
    assert 'Camry' in directory['brands']['Toyota'] and 'Camry' not in directory['brands']['BMW']
    assert 'Camry' in seller.call('models', make='Тойота', q='Cam', **choices)
    assert 'XV70' in seller.call('models', make='Toyota', model='Camry', **choices)
    both = dict(category='cars',make='BMW',model='M5',alt_make='Audi',alt_model='R8')
    assert seller.call('search',**both)['count'] == 2
    assert seller.call('search',**both,**{'f_Поколение':'другое'})['count'] == 1
    assert not seller.call('search',**both,alt_generation='другое',**{'f_Поколение':'другое'})['count']
    seller.call('subscribe',filters=both)
    assert both in [row['filters'] for row in seller.call('init')['searches']]
    bounds = {'lo_Объём, л':'4', 'hi_Мощность, л.с.':'600', 'km_min':38000, 'km':39000}
    assert seller.call('search', category='cars', photo='on', **bounds)['count'] == 1
    assert not seller.call('search', category='cars', **(bounds | {'lo_Объём, л':5}))['count']
    for invalid in [{'lo_Объём, л':3, 'hi_Объём, л':2}, {'hi_Объём, л':'NaN'},
                    {'min':10, 'max':9}, {'km_min':19,'km':18}, {'from':2019,'to':2018}]:
        seller.call('search', expected=400, **invalid)
        seller.call('subscribe', expected=400, filters=invalid)
    required = dict(place='extra', required=True)
    parent = node('snow','tires',form_settings={'f_Шипы':required})
    child = node('snow-xl','snow')
    admin.call('categories_import',payload=json.dumps([child,parent]))
    for action in ['category','categories_import']:
        for invalid in [dict(form_settings={'make':dict(place='off', required=False)}),
                        dict(form_settings={'f_Лишнее':required}),
                        dict(field_rules={'Сезон':dict(field='Шипы', **{'in':['Да']})})]:
            item = child | invalid
            admin.call(action, expected=400, **(item if action=='category' else dict(payload=json.dumps([item]))))
    product = dict(title='Шины XL',category='snow-xl',price=10000,city='Тула',attrs={'Сезон':'Зима'})
    listing = seller.call('save',status='draft',**product)['id']
    seller.call('save',expected=400,id=listing,**product)
    seller.call('save',id=listing,**(product | {'attrs':{'Сезон':'Лето'}}))
    admin.call('category',**child,form_settings={'description':dict(place='off',required=True)})
    moderator.call('transition',expected=400,id=listing,status='published')
    product.update(description='Новый комплект',attrs={'Сезон':'Зима','Шипы':'Да'})
    admin.call('category',**child,form_settings={'photo':required})
    seller.call('save',expected=400,id=listing,**product)
    admin.call('category',**child,form_settings={})
    seller.call('save',id=listing,**product)
    moderator.call('transition',id=listing,status='published')
    assert not seller.call('search',photo=True,id=listing)['count']
    print('OK: dependent choices, ranges, inherited conditional requirements, drafts and revalidation')


if __name__ == '__main__':
    with demo():
        admin = Client(1)
        test_tree(admin)
        test_product(admin)
        test_forms(admin)
