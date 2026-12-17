"""Black-box acceptance checks against a fresh, disposable demo database."""
import io
import csv
import json
import os
import re
import subprocess
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone

import requests
from PIL import Image, ImageDraw

base = os.environ['TEST_URL']


class Client:
    def __init__(self, phone=None):
        self.http = requests.Session()
        self.http.headers['Origin'] = base
        if phone:
            code = self.call('code', phone=phone)['demoCode']
            self.call('login', phone=phone, code=code, consent=True, name='Иван')

    def call(self, action, expected=200, **fields):
        response = self.http.post(base+'/api/'+action, json=fields, timeout=15)
        assert response.status_code == expected, (action, response.status_code, response.text[:250])
        return response.json()


guest = Client()
assert guest.call('init')['demo']
guest.call('mine', 401)
admin, moderator, dealer, store, buyer, seller = [Client(f'7000000000{number}') for number in range(1, 7)]
seller.call('dashboard', 403)
assert 'finance' not in moderator.call('dashboard')
assert 'finance' in admin.call('dashboard')
moderator.call('plan', 403)
buyer.call('office', 403, company=1)
assert dealer.call('office', company=1)['access'] == 'owner'
assert store.call('office', company=2)['kind'] == 'shop'
assert guest.call('company', id=1)['team']
assert guest.call('models', q='Тойота Камри')[0]['model'] == 'Camry'
camry=guest.call('models',q='Тойота Камри')[0]
versions=guest.call('versions',model_id=camry['id'])
assert len(versions)==camry['versions'] and len(versions)>1
assert any(row['source']=='US EPA' and row['details']['years'] for row in versions)
assert versions==guest.call('versions',make='TOYOTA',model='camry')
moderator.call('version',403,model_id=camry['id'],code='test',generation='T')
guest.call('versions',403,all=True,model_id=camry['id'])
sample=dict(kind='car',make='Test',model='Versioned',versions=[dict(code='ax',generation='II',body_index='Index42',year_from=2020,year_to=2022,trim='Comfort')])
for _ in range(2):
    admin.call('catalog_import',format='json',payload=json.dumps([sample]))
model=guest.call('models',q='Index42')[0]
assert model['versions']==1
record=guest.call('versions',model_id=model['id'])[0]
assert record['details']['trim']=='Comfort'
admin.call('version',id=record['id'],enabled=False)
assert not guest.call('versions',model_id=model['id'])
assert not guest.call('models',q='Index42')
admin.call('version',model_id=model['id'],code='ax',trim='Sport',restyling='I')
assert guest.call('versions',model_id=model['id'])[0]['details']['trim']=='Sport'
sheet=io.StringIO()
writer=csv.writer(sheet)
writer.writerow(['kind','make','model','versions'])
writer.writerow(['car','Test','Versioned',json.dumps([{'code':'ax','trim':'FromCSV'}])])
admin.call('catalog_import',format='csv',payload=sheet.getvalue())
assert guest.call('versions',model_id=model['id'])[0]['details']['trim']=='FromCSV'
xml='<feed><item><kind>car</kind><make>Test</make><model>Versioned</model><versions>[{"code":"ax","trim":"FromXML"}]</versions></item></feed>'
admin.call('catalog_import',format='xml',payload=xml)
updated=guest.call('versions',model_id=model['id'])
assert len(updated)==1 and updated[0]['id']==record['id'] and updated[0]['details']['trim']=='FromXML'
sample['model']='RollbackVersion'
sample['versions'][0]['year_to']=1998
admin.call('catalog_import',400,format='json',payload=json.dumps([sample]))
assert not guest.call('models',q='RollbackVersion')
print('OK: vehicle versions, EPA seed, CSV/XML/JSON updates, catalog visibility and rollback')
assert guest.call('search', q='БМВ', category='cars', min=100000, max=10000000, **{'f_Кузов':'Седан'})['count'] == 1
assert guest.call('search', radius=30, lat='55.75', lon='37.62')['count'] > 0
assert guest.call('search', q='P85020')['count'] == 1
assert guest.call('search', q='Пит-стоп')['items'][0]['id']==14
assert guest.call('search', q='Седан')['count']>=1
assert guest.call('search', make='БМВ',model='M5',offset=24)=={'count':1,'items':[]}
assert guest.call('search', make='Volkswagen',category='parts')['count']==0
assert guest.call('search', model='Golf',category='tires')['count']==0
golf=next(row for row in guest.call('models',q='Volkswagen Golf') if row['model']=='Golf')
guest.call('garage',401)
buyer.call('garage',404,model=-1)
for _ in range(2):
    assert len(buyer.call('garage',model=golf['id']))==1
assert not seller.call('garage',model=golf['id'],remove=True)
assert buyer.call('init')['garage'][0]['id']==golf['id']
assert not buyer.call('garage',model=golf['id'],remove=True)
assert guest.call('search',fits=golf['id'])['count']==2
assert guest.call('compatibility',listing=10)[0]['family']=='part'
assert buyer.call('geocode',address='Москва')['lat']>50
for fmt, payload in [('json','[{"kind":"car","make":"Test","model":"One"}]'),('csv','kind,make,model\ncar,Test,Two'),('xml','<feed><item><kind>car</kind><make>Test</make><model>Three</model></item></feed>')]:
    assert admin.call('catalog_import', format=fmt, payload=payload)['count'] == 1
seller.call('propose', kind='special',make='Test',model='Loader')
proposal=admin.call('dashboard')['suggestions'][0]
assert not guest.call('models', q='Test Loader')
admin.call('model', **proposal)
assert guest.call('models', q='Test Loader')
print('OK: users, roles, catalog formats, search and geography')

photo=Image.new('RGB',(800,450),'#343131')
draw=ImageDraw.Draw(photo)
draw.rectangle((240,290,560,360),fill='white')
for left in range(255,540,23):
    draw.rectangle((left,302,left+10,348),fill='black')
source=io.BytesIO()
metadata=Image.Exif()
metadata[270]='private metadata'
photo.save(source,format='JPEG',quality=96,exif=metadata)
response=seller.http.post(base+'/media',data=source.getvalue(),headers={'X-Masks':'[[0.1,0.1,0.15,0.15]]'})
assert response.ok, response.text
media=response.json()
assert len(media['regions'])>=2, media
photo_url=base+'/photo/'+media['id']+'/large'
assert guest.http.get(photo_url).status_code==404
encoded=Image.open(io.BytesIO(seller.http.get(photo_url).content))
assert not encoded.getexif()
assert max(encoded.getpixel((403,320))) < 70
assert encoded.getpixel((110,70))[0]<40
assert seller.http.post(base+'/media',data=b'bad file').status_code==400
print('OK: decoded upload, private preview, automatic and manual masks, EXIF')

data=dict(category='cars',title='Toyota Camry',city='Омск',make='Toyota',model='Camry',year=2020,km=92000,price=2200000,vin='JTNB11HK000000001',media=[media['id']])
listing=seller.call('save',status='draft',**data)['id']
assert not guest.call('search',id=listing)['items']
buyer.call('save',403,id=listing,**data)
seller.call('save',id=listing,**data)
store.call('subscribe',filters={'make':'БМВ'})
buyer.call('subscribe',filters={'category':'cars','q':'Тойота','city':'Омск'})
moderator.call('transition',id=listing,status='published')
assert guest.http.get(photo_url).ok
assert guest.call('search',q='камри',category='cars')['count']==1
assert buyer.call('init')['alerts']
assert not store.call('init')['alerts']
assert len(seller.call('history',id=listing))==3
seller.call('save',400,**data)
buyer.call('mark',id=listing,kind='favorite')
assert buyer.call('collection',kind='favorite')[0]['id']==listing
assert buyer.call('contact',id=listing)['phone'].endswith('06')

def reserve(index):
    fields={**data,'price':1800000+index,'vin':f'JTNB11HK00000000{index}'}
    return seller.http.post(base+'/api/save',json=fields).status_code


with ThreadPoolExecutor(max_workers=2) as workers:
    assert sorted(workers.map(reserve,[2,3])) == [200,400]
print('OK: drafts, moderation, notifications, concurrent quota, duplicate VIN, saved lists')

dialog=buyer.call('send',listing=listing,body='Здравствуйте!')['dialog']
assert seller.call('dialogs')[0]['unread']==1
assert seller.call('read',dialog=dialog)[0]['body']=='Здравствуйте!'
seller.call('send',dialog=dialog,body='Добрый день',photo=media['id'])
assert len(buyer.call('read',dialog=dialog))==2
buyer.call('block',dialog=dialog)
seller.call('send',400,dialog=dialog,body='Нет')
buyer.call('block',dialog=dialog,remove=True)
buyer.call('order',listing=10,quantity=2)
order=store.call('orders')[0]
assert order['quantity']==2
store.call('fulfill',id=order['id'])
assert buyer.call('orders')[0]['status']=='done'
print('OK: chat, read state, blocking, product reservation and fulfillment')


def checkout(client,product,success=True,**fields):
    key=str(uuid.uuid4())
    invoice=client.call('buy',product=product,request=key,**fields)
    assert client.call('buy',product=product,request=key,**fields)['id']==invoice['id']
    for _ in range(2):
        assert client.call('settle',id=key,success=success)['state']==('paid' if success else 'failed')
    return key


checkout(seller,'boost',listing=listing)
assert guest.call('search',id=listing)['items'][0]['promoted']
checkout(seller,'pack',False)
key=checkout(seller,'pack')
assert seller.call('payments')['credits']['pack']==5
admin.call('refund',id=key)
assert seller.call('payments')['credits']['pack']==0


def expiry(plan):
    office=dealer.call('office',company=1)
    assert office['plan']==plan and not office['trial']
    return datetime.fromisoformat(office['valid_until'])


now=datetime.now(timezone.utc)
dealer.call('buy',400,product='start',company=1,request=str(uuid.uuid4()))
dealer.call('organization',company=1,name='Атлас Моторс',branches='')
checkout(dealer,'start',company=1,annual=True)
assert timedelta(days=364)<expiry('start')-now<timedelta(days=367)
checkout(dealer,'pro',company=1)
upgraded=expiry('pro')
assert timedelta(days=65)<upgraded-now<timedelta(days=73)
checkout(dealer,'pro',company=1)
assert timedelta(days=28)<=expiry('pro')-upgraded<=timedelta(days=31)
checkout(dealer,'business',company=1)
assert timedelta(days=259)<expiry('business')-now<timedelta(days=289)
print('OK: idempotent checkout, failure, refund, promotion, prorated plan changes and renewal')

stale=str(uuid.uuid4())
dealer.call('buy',product='start',request=stale,company=1)
dealer.call('member',company=1,phone='70000000005',access='editor')
blocked=dealer.call('settle',id=stale,success=True)
assert blocked['state']=='paid' and blocked['issue']
assert dealer.call('office',company=1)['plan']=='business'
dealer.call('member',company=1,remove=5)
assert dealer.call('settle',id=stale,success=True)['issue']
assert not dealer.call('settle',id=stale,retry=True)['issue']
activated=expiry('start')
assert not dealer.call('settle',id=stale,retry=True)['issue']
assert expiry('start')==activated
checkout(dealer,'business',company=1)

database=os.environ['DATABASE_URL']
assert re.fullmatch('postgres:///takt_test_[0-9]+',database)
renewal=str(uuid.uuid4())
dealer.call('buy',product='renew',listing=1,request=renewal)
subprocess.run(['psql',database,'-Xq','-v','ON_ERROR_STOP=1','-c',
    "UPDATE listings SET status='archived',auto_expired=true,expires=now()-interval '1 minute' WHERE id=1"],check=True)
assert not guest.call('search',id=1)['items']
assert not dealer.call('settle',id=renewal,success=True)['issue']
assert guest.call('search',id=1)['count']==1
manual=str(uuid.uuid4())
dealer.call('buy',product='renew',listing=7,request=manual)
dealer.call('transition',id=7,status='archived')
assert dealer.call('settle',id=manual,success=True)['issue']
assert not guest.call('search',id=7)['items']
assert admin.call('refund',id=manual)['state']=='refunded'
assert dealer.call('settle',id=manual,retry=True)['state']=='refunded'
print('OK: delayed payments, seat and branch checks, safe renewal, retry and demo refund')

for fmt, payload in [('csv','external,category,title,price,stock,city\na,parts,Фильтр,1400,8,Пермь'),('xml','<feed><item><external>b</external><category>parts</category><title>Помпа</title><price>2200</price><stock>2</stock><city>Тула</city></item></feed>'),('json','[{"external":"c","category":"parts","title":"Радиатор","price":4500,"stock":12,"city":"Пермь"}]')]:
    assert store.call('import',company=2,format=fmt,payload=payload)['count']==1
bad=store.call('import',company=2,format='csv',sync=True,payload='external,title\nd,Неполный')
assert bad.get('error')
assert store.call('office',company=2)['imports'][0]['report']['error']
assert store.call('import',company=2,format='json',sync=True,payload=payload)['archived']==2
assert admin.call('dashboard')['finance']['revenue']>0
print('OK: three inventory formats, sync, rollback and reports')


def seller_record():
    return next(row for row in admin.call('dashboard')['users'] if row['phone']=='70000000006')


seller_id=seller_record()['id']
for days in [7,-1]:
    admin.call('access',id=seller_id,role='member',days=days)
    admin.call('access',id=seller_id,role='moderator')
    record=seller_record()
    assert record['blocked'] and record['role']=='moderator'
    admin.call('access',id=seller_id,role='member',days='')
    admin.call('access',400,id=seller_id,role='member',days=-2)
    assert seller_record()['blocked']
    admin.call('access',id=seller_id,role='member',days='0')
    assert not seller_record()['blocked']
admin.call('access',id=seller_id,role='member',days=-1)
print('OK: role-only changes preserve temporary and indefinite bans until explicit removal')
