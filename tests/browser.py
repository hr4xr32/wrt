"""Exercise responsive routes, search controls and authenticated forms on a demo server."""
import os
import shutil
from playwright.sync_api import sync_playwright

origin=os.environ['TEST_URL']
issues=[]


def visit(page,path,ready=None):
    response=page.goto(origin+path,wait_until='domcontentloaded')
    assert response.ok,(path,response.status)
    page.locator('.loading').wait_for(state='detached')
    if ready:
        page.wait_for_selector(ready)
    page.evaluate('document.fonts.ready')
    if page.evaluate('Math.max(document.body.scrollWidth, document.documentElement.scrollWidth) > innerWidth+2'):
        issues.append(f'overflow: {path} at {page.viewport_size["width"]}px')
    if page.get_by_text('Раздел недоступен').count():
        issues.append('screen: '+path)


def login(browser,phone,width=390):
    page=browser.new_page(viewport={'width':width,'height':844})
    page.set_default_timeout(5000)
    page.on('pageerror',lambda error:issues.append(str(error)))
    page.on('response',lambda response:issues.append(f'{response.status}: {response.url}') if response.status>=400 else None)
    visit(page,'/account','#login')
    page.fill('#login [name=phone]',phone)
    page.click('#login .accent')
    page.check('#verify [name=consent]')
    page.click('#verify button')
    page.wait_for_selector('#content')
    return page


def member(page,**fields):
    response=page.request.post(origin+'/api/member',data={'company':1,**fields},headers={'Origin':origin})
    assert response.ok,response.text()


def stable_layout(page):
    pending=[]
    page.route('**/api/init',pending.append)
    for path,ready in [('/', '#expand'),('/search?category=cars&make=BMW&sort=low&city=Москва', '#expand'),('/offer/10', '#reserve')]:
        with page.expect_request('**/api/init'):
            page.goto(origin+path)
        page.evaluate('document.fonts.ready')
        assert page.locator(ready).is_disabled()
        if path.startswith('/search'):
            params=page.locator('#finder').evaluate('form => Object.fromEntries(new FormData(form))')
            assert params['city']=='Москва' and params['sort']=='low'
            page.fill('.basic [name=model]', 'M5')
        cards=page.locator('section.cards').first
        top=cards.bounding_box()['y']
        pending.pop().continue_()
        page.wait_for_selector(ready+':enabled')
        assert abs(cards.bounding_box()['y']-top)<1,path
        if path.startswith('/search'):
            assert page.input_value('.basic [name=model]')=='M5'
            assert page.input_value('#finder [name=city]')=='Москва'
            assert page.input_value('#sort select')=='low'
    page.unroute('**/api/init')


def responsive_header(page):
    visit(page,'/','#expand:enabled')
    page.evaluate('''() => {
        document.querySelector('#city').textContent='Петропавловск-Камчатский'
        document.querySelector('#username').textContent='Очень длинное имя покупателя'
    }''')
    for width in [320,390,801,820,1024,1440,390]:
        page.set_viewport_size({'width':width,'height':844})
        page.evaluate('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done())))')
        for selector in ['header nav','.logo','.categories']:
            assert page.locator(selector).evaluate('el => el.scrollWidth <= el.clientWidth + 1'),(selector,width)
        assert page.locator('.categories .active').is_visible()
        assert page.locator('.categories .active .category-marker').evaluate('''marker => {
            const rect = marker.getBoundingClientRect()
            const icon = marker.nextElementSibling.getBoundingClientRect()
            return rect.width >= 44 && rect.width === rect.height && getComputedStyle(marker).borderRadius === '50%'
                && Math.abs(rect.left + rect.right - icon.left - icon.right) < 2
                && Math.abs(rect.top + rect.bottom - icon.top - icon.bottom) < 2
        }'''),width
        assert page.locator('.categories a:visible').count()==page.locator('.categories a').count()
        assert page.evaluate('document.documentElement.scrollWidth === innerWidth')
    assert page.locator('.categories a[aria-label] svg').count()>=8


def search_tabs(page):
    pending=[]
    delayed=[]
    def delay_tires(route):
        query=route.request.post_data_json
        if query.get('category')=='tires' and not query.get('count_only'):
            delayed.append(route)
        else:
            route.continue_()
    page.route('**/api/search',delay_tires)
    page.route('**/api/init', pending.append)
    with page.expect_request('**/api/init'):
        page.goto(origin+'/')
    page.click('[data-cat=tires]')
    assert page.url == origin+'/' and page.input_value('#finder [name=category]')=='tires'
    assert page.locator('[data-cat=tires] .category-marker').count()==1
    assert page.locator('.category-marker,#filters').evaluate_all('nodes => nodes.every(node => !node.getAnimations().length)')
    pending.pop().continue_()
    page.wait_for_selector('#expand:enabled')
    page.unroute('**/api/init')
    page.select_option('[name="f_Вид"]','Диски')
    page.fill('#finder [name=min]','5000')
    page.click('[data-cat=special]')
    page.locator('.cards article').filter(has_text='Komatsu').wait_for()
    with page.expect_response('**/api/search'):
        delayed.pop().continue_()
    page.unroute('**/api/search')
    assert 'Komatsu' in page.inner_text('.cards')
    assert not page.input_value('#finder [name=min]') and not page.locator('#tire-calc-btn').count()
    page.select_option('[name="f_Вид"]','Экскаватор')
    page.press('[data-cat=special]','ArrowRight')
    assert page.get_attribute('[role=tab][aria-selected=true]','data-cat')=='parts'
    page.press('[data-cat=parts]','ArrowRight')
    page.locator('.cards article').filter(has_text='Continental').wait_for()
    assert page.input_value('#finder [name=min]')=='5000' and page.input_value('[name="f_Вид"]')=='Диски'
    page.click('.reset-filters')
    assert not page.input_value('#finder [name=min]') and page.input_value('[name=category]')=='tires'
    page.click('[data-cat=special]')
    assert page.input_value('[name="f_Вид"]')=='Экскаватор'
    assert page.url==origin+'/' and page.locator('#finder').count()==1
    page.click('.search-actions .accent')
    page.wait_for_url('**/search?**')
    assert 'category=special' in page.url and 'min=' not in page.url and not page.locator('.categories').count()


def filter_badge(page):
    visit(page,'/','#expand:enabled')
    badge=page.locator('#expand small')
    assert badge.is_hidden()
    page.click('#expand')
    page.fill('#advanced [name=km_min]','1000')
    page.fill('#advanced [name=km]','10000')
    assert badge.inner_text()=='1'
    page.check('#advanced [aria-label="Чёрный"]')
    page.click('#expand')
    assert badge.inner_text()=='2' and page.locator('#advanced').is_hidden()
    page.click('[data-cat=special]')
    assert badge.is_hidden()
    page.click('[data-cat=cars]')
    assert badge.inner_text()=='2'
    page.click('.reset-filters')
    assert badge.is_hidden()


def storefront(page):
    visit(page,'/','#finder')
    assert page.locator('.finder .categories').count()==1
    assert page.locator('.hero .feature:visible').count()==1
    assert page.locator('.hero .panorama.current img').evaluate('async image => { await image.decode(); return image.naturalWidth > 0 }')
    assert page.locator('.finder').evaluate('node => getComputedStyle(node).backgroundColor')=='rgb(255, 255, 255)'
    assert page.locator('.category-marker,.search-actions .accent').evaluate_all("nodes => nodes.length===2 && nodes.every(node => getComputedStyle(node).backgroundColor==='rgb(193, 250, 74)')")
    hero=page.locator('.hero').bounding_box()
    finder=page.locator('.finder').bounding_box()
    link=page.locator('.hero .feature:visible').bounding_box()
    assert link['y']+link['height'] < finder['y'] < hero['y']+hero['height']
    assert page.locator('.basic .interval input').count()==6
    for control in ['[data-slide="1"]','.feature:visible','#expand','[data-view=grid]','#sort a']:
        box=page.locator(control).bounding_box()
        assert box['width']>=44 and box['height']>=44,(control,box)


with sync_playwright() as runner:
    exe=os.environ.get('PLAYWRIGHT_CHROMIUM') or (None if os.path.exists(runner.chromium.executable_path) else shutil.which('chromium'))
    browser=runner.chromium.launch(executable_path=exe,args=['--no-sandbox'])
    guest=browser.new_page(viewport={'width':390,'height':844},reduced_motion='reduce')
    guest.set_default_timeout(5000)
    stable_layout(guest)
    responsive_header(guest)
    search_tabs(guest)
    filter_badge(guest)
    guest.close()
    phone=login(browser,'70000000009')
    phone.click('#sections')
    phone.click('.mobile-menu-list [href="/account?tab=garage"]')
    phone.wait_for_url('**/account?tab=garage')
    phone.wait_for_selector('#content')
    assert 'Мой гараж' in phone.inner_text('#sections')
    storefront(phone)
    first=phone.locator('.feature:visible').get_attribute('href')
    first_photo=phone.locator('.panorama.current img').get_attribute('src')
    phone.click('[data-slide="1"]')
    assert phone.inner_text('#position')=='02'
    assert first!=phone.locator('.feature:visible').get_attribute('href')
    assert first_photo!=phone.locator('.panorama.current img').get_attribute('src')
    phone.locator('.feature:visible').press('ArrowLeft')
    assert phone.locator('.feature:focus').get_attribute('href')==first
    assert phone.locator('.panorama.current img').get_attribute('src')==first_photo
    assert phone.locator('.categories [aria-selected=true]').get_attribute('href')=='/category/cars'
    assert phone.locator('.categories a').evaluate_all('links=>links.every(link=>!link.innerText.trim() && link.ariaLabel && link.offsetHeight>=44)')
    filters=phone.locator('#expand').bounding_box()
    search=phone.locator('.search-actions .accent').bounding_box()
    assert search['y']>=filters['y']+filters['height']+8 and search['height']>=48
    phone.click('[data-view=list]')
    assert phone.locator('.cards.list-view').count()==1
    phone.click('[data-view=grid]')
    phone.click('#expand')
    phone.locator('#advanced:visible').wait_for()
    assert phone.locator('#expand').get_attribute('aria-expanded')=='true'
    phone.keyboard.press('Escape')
    assert phone.evaluate('document.activeElement.id')=='expand'
    assert phone.locator('#advanced').is_hidden()
    assert phone.is_disabled('#finder [name=model]')
    phone.fill('#finder [name=make]','Тойота')
    phone.locator('[role=option]').filter(has_text='Toyota').first.click()
    phone.fill('#finder [name=model]','Camry')
    phone.locator('[role=option]:visible').filter(has_text='Camry').first.wait_for()
    phone.keyboard.press('ArrowDown')
    phone.keyboard.press('Enter')
    phone.fill('#finder [name="f_Поколение"]','XV70')
    phone.fill('#finder [name=make]','BMW')
    assert not phone.input_value('#finder [name=model]') and phone.is_disabled('#finder [name="f_Поколение"]')
    phone.click('#add-car')
    assert phone.is_disabled('[name=alt_model]')
    phone.fill('[name=alt_make]','Audi')
    phone.fill('[name=alt_model]','R8')
    phone.locator('.search-actions .accent').filter(has_text='Показать · 2').wait_for()
    phone.keyboard.press('Escape')
    phone.click('#remove-car')
    assert phone.is_hidden('#other-car') and not phone.input_value('[name=alt_model]')
    phone.fill('#finder [name=min]','10')
    phone.fill('#finder [name=max]','1')
    assert not phone.locator('#finder').evaluate('form => form.checkValidity()')
    phone.fill('#finder [name=max]','')
    phone.locator('.search-actions .accent').filter(has_text='Показать · 1').wait_for()
    phone.click('#finder .accent')
    phone.wait_for_url('**/search?**')
    assert phone.locator('.cards article').count()==1
    visit(phone,'/search?category=cars&make=NonexistentBrand','.cards .empty')
    phone.locator('.cards .empty a').click()
    phone.wait_for_url('**/category/cars')
    phone.locator('.cards article').first.wait_for()
    visit(phone,'/catalog?q=Volkswagen%20Golf','#catalog [data-garage]')
    held=[]
    def delayed(route):
        if route.request.post_data_json['q']=='BMW':
            held.append(route)
        else:
            route.continue_()
    phone.route('**/api/models',delayed)
    phone.fill('#models-form [name=q]','BMW')
    with phone.expect_request('**/api/models'):
        phone.evaluate('document.querySelector("#models-form").requestSubmit()')
    phone.fill('#models-form [name=q]','Toyota Camry')
    phone.evaluate('document.querySelector("#models-form").requestSubmit()')
    phone.locator('#catalog').get_by_text('Toyota Camry',exact=True).first.wait_for()
    with phone.expect_response('**/api/models'):
        held[0].fulfill(json=[])
    phone.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
    assert phone.locator('#catalog').get_by_text('Toyota Camry',exact=True).count()>0
    phone.unroute('**/api/models')
    visit(phone,'/catalog?q=Volkswagen%20Golf','#catalog [data-garage]')
    golf=phone.locator('#catalog .item').filter(has=phone.get_by_text('Volkswagen Golf',exact=True)).first
    golf.locator('[data-garage]').click()
    golf.get_by_text('В гараже',exact=True).click()
    phone.wait_for_selector('[data-remove-model]')
    phone.locator('#content a[href*="/category/parts?"]').click()
    phone.wait_for_selector('#finder [name=fits]')
    assert phone.locator('#finder [name=fits] option:checked').inner_text()=='Volkswagen Golf'
    assert phone.locator('.cards article').count()==1
    for code in ['brakes','brake-pads']:
        phone.locator(f'.subcats a[href^="/category/{code}?"]').click()
        phone.wait_for_selector('#finder[data-root=parts] [name=fits]')
        assert not phone.locator('.categories').count()
        assert phone.locator('#finder [name=fits] option:checked').inner_text()=='Volkswagen Golf'
        assert phone.evaluate('document.body.scrollWidth <= innerWidth')
    assert phone.locator('.crumb a').all_text_contents()==['Главная','Запчасти','Тормозная система']
    phone.locator('.cards a[href="/offer/10"]').first.click()
    phone.click('#reserve')
    phone.wait_for_selector('#act [name=quantity]')
    assert phone.locator('#act .accent').inner_text()=='Оформить заказ'
    phone.keyboard.press('Escape')
    visit(phone,'/category/summer-tires','#tire-calc-btn')
    assert phone.locator('#finder[data-root=tires]').count()==1 and not phone.locator('.categories').count()
    phone.click('#expand')
    assert phone.is_disabled('[name="f_Шипы"]')
    phone.select_option('[name="f_Сезон"]','Зима')
    phone.select_option('[name="f_Шипы"]','Да')
    phone.select_option('[name="f_Сезон"]','Лето')
    assert phone.is_disabled('[name="f_Шипы"]') and not phone.input_value('[name="f_Шипы"]')
    visit(phone,'/account?tab=garage','[data-remove-model]')
    phone.click('[data-remove-model]')
    phone.locator('#content .empty').wait_for()
    visit(phone,'/map?offset=48','#radius')
    phone.click('#radius button')
    phone.wait_for_url('**/map?lat=**')
    assert 'offset' not in phone.url
    phone.wait_for_selector('.cards article')
    visit(phone,'/sell','#publish')
    phone.click('#publish .accent')
    assert phone.is_visible('#publish [name=title][aria-invalid]') and phone.is_disabled('#publish [name=model]')
    phone.fill('#publish [name=title]','Toyota Camry')
    phone.fill('#publish [name=make]','Toyota')
    phone.fill('#publish [name=model]','Camry')
    phone.fill('#publish [name=year]','2019')
    phone.click('#publish .accent')
    phone.fill('#publish [name="attr_Объём, л"]','3.5')
    phone.click('#prev-step')
    phone.click('#pick-version')
    phone.locator('details.version').filter(has_text='XV70').first.locator('summary').click()
    phone.locator('[data-apply-version]:visible').first.click()
    assert phone.input_value('#publish [name="attr_Объём, л"]')=='3.5'
    assert phone.input_value('#publish [name="attr_Поколение"]')=='XV70'
    phone.fill('#publish [name=make]','')
    assert phone.is_disabled('#publish [name=model]') and not phone.input_value('#publish [name=model]')
    phone.select_option('#publish [name=category]','parts')
    phone.fill('#publish [name=title]','Комплект колодок')
    for _ in range(3): phone.click('#publish .accent')
    phone.click('#publish .accent')
    assert phone.is_visible('#publish [name=price][aria-invalid]')
    phone.fill('#publish [name=price]','4500')
    phone.fill('#publish [name=city]','Тула')
    phone.click('#publish .draft')
    phone.wait_for_url('**/account')
    phone.click('a[href^="/sell?id="]')
    for _ in range(4): phone.click('#publish .accent')
    phone.wait_for_url('**/account')
    phone.get_by_text('На проверке',exact=False).first.wait_for()
    for path in ['/catalog','/category/tires','/category/special','/offer/1','/offer/10','/offer/12','/company/1','/company/2','/favorites','/compare','/billing','/account?tab=profile','/account?tab=searches','/account?tab=alerts','/messages','/orders','/map','/office']:
        visit(phone,path)
    visit(phone,'/billing','[data-buy=pack]')
    phone.click('[data-buy=pack]')
    phone.click('#success')
    phone.get_by_text('Оплачено',exact=True).first.wait_for()
    visit(phone,'/offer/1','#message')
    assert phone.locator('#message').evaluate('node => node.getBoundingClientRect().right <= innerWidth-16')
    phone.click('#zoom')
    phone.locator('.viewer img').wait_for()
    phone.keyboard.press('Escape')
    phone.click('#message')
    phone.fill('#act [name=body]','Добрый день! Можно осмотреть?')
    phone.click('#act button')
    phone.wait_for_selector('.bubble')
    conversation=phone.url.removeprefix(origin)
    phone.route('**/api/dialogs',lambda route:route.fulfill(json=[]))
    visit(phone,conversation,'.thread .bubble')
    assert phone.locator('#listing').is_hidden()
    phone.unroute('**/api/dialogs')
    phone.add_init_script('''window.WebSocket=class extends WebSocket {
        constructor(...options) { super(...options); window.chatSocket=this }
    }''')
    visit(phone,conversation,'#listing[href]')
    with phone.expect_websocket(timeout=5000):
        phone.evaluate('''async () => {
            const current=window.chatSocket
            if (current.readyState !== WebSocket.OPEN)
                await new Promise(resolve=>current.addEventListener('open',resolve,{once:true}))
            current.close()
        }''')
    phone.evaluate('''async () => {
        const next=window.chatSocket
        if (next.readyState !== WebSocket.OPEN)
            await new Promise(resolve=>next.addEventListener('open',resolve,{once:true}))
    }''')
    dealer=login(browser,'70000000003',1320)
    visit(dealer,'/billing?company=1','[data-buy=start]')
    dealer.locator('[data-buy=start]').first.click()
    dealer.wait_for_selector('#success')
    member(dealer,phone='70000000005',access='editor')
    dealer.click('#success')
    dealer.wait_for_selector('#reapply')
    member(dealer,remove=5)
    dealer.click('#reapply')
    dealer.wait_for_url('**/billing')
    dealer.wait_for_selector('[data-invoice]')
    assert not dealer.get_by_text('Оплачено · нужна активация').count()
    visit(dealer,'/billing?company=1','[data-buy=business]')
    dealer.locator('[data-buy=business]').first.click()
    dealer.click('#success')
    dealer.wait_for_url('**/billing')
    for tab in ['items','feed','team','settings']:
        visit(dealer,'/office?company=1&tab='+tab)
    visit(dealer,'/messages','#list .item')
    dealer.click('#list .item a')
    dealer.wait_for_selector('.thread .bubble')
    assert dealer.locator('#list .tag').count()==0
    dealer.fill('#send [name=body]','Да, сегодня в 18:00')
    dealer.click('#send button')
    phone.locator('.thread').get_by_text('Да, сегодня в 18:00').wait_for()
    admin=login(browser,'70000000001',1440)
    visit(admin,'/catalog?q=Test%20Versioned','[data-model]')
    admin.locator('[data-model]').first.click()
    admin.click('#add-version')
    admin.fill('#edit-version [name=code]','browser-1')
    admin.fill('#edit-version [name=generation]','GEN42')
    admin.click('#edit-version button')
    admin.locator('summary').filter(has_text='GEN42').wait_for()
    for tab in ['pending','complaints','reviews','users','roles','categories','suggestions','companies','plans','services','promos','payments','pages','ads','settings','audit']:
        visit(admin,'/admin?tab='+tab)
    visit(admin,'/admin?tab=categories','[data-edit]')
    admin.locator('.row').filter(has_text='brakes').filter(has=admin.locator('[data-edit]')).last.locator('[data-edit]').click()
    assert admin.input_value('#edit [name=parent_slug]')=='parts'
    assert admin.locator('#edit option:is([value=brakes],[value=brake-pads])').count()==0
    admin.keyboard.press('Escape')
    admin.locator('.row').filter(has_text='services').last.locator('[data-configure]').click()
    admin.select_option('[data-config=make] select','off')
    assert admin.input_value('[data-config=model] select')=='off'
    admin.click('#new-field summary')
    admin.fill('#field-editor [name=new_name]','Гарантия')
    admin.click('#append-field')
    admin.select_option('[data-config="f_Гарантия"] select','basic')
    admin.check('[data-config="f_Гарантия"] input')
    with admin.expect_navigation(): admin.click('#field-editor .accent')
    visit(phone,'/category/services','.basic [name="f_Гарантия"]')
    assert not phone.locator('#finder [name=make]').count()
    visit(phone,'/sell','#publish')
    phone.select_option('#publish [name=category]','services')
    phone.fill('#publish [name=title]','Диагностика')
    phone.press('#publish [name=title]','Enter')
    phone.click('#publish .accent')
    phone.wait_for_selector('[name="attr_Гарантия"][aria-invalid]')
    phone.fill('[name="attr_Гарантия"]','12 месяцев')
    phone.click('#publish .accent')
    phone.wait_for_selector('#photos')
    visit(admin,'/admin?tab=users','[data-edit]')
    seller=admin.locator('.row').filter(has_text='70000000006').filter(has_text='Заблокирован')
    seller.locator('[data-edit]').click()
    assert admin.input_value('#edit [name=days]')==''
    admin.select_option('#edit [name=role]','moderator')
    with admin.expect_request('**/api/access') as change:
        admin.click('#edit button')
    assert 'days' not in change.value.post_data_json
    seller.filter(has_text='Модератор').wait_for()
    visit(admin,'/admin?tab=categories','#add')
    admin.click('#add')
    admin.fill('#edit [name=slug]','accessories')
    admin.fill('#edit [name=title]','Аксессуары')
    admin.fill('#edit [name=active_limit]','7')
    admin.fill('#edit [name=period_limit]','14')
    admin.click('#edit button')
    admin.get_by_text('Аксессуары', exact=True).first.wait_for()
    # --- Mobile bottom nav & bottom-sheet menu (390x844) ---
    visit(phone,'/','#finder')
    assert phone.locator('.bottom a.active').get_attribute('href')=='/'
    visit(phone,'/favorites','#screen')
    assert phone.locator('.bottom a.active').get_attribute('href')=='/favorites'
    phone.click('#more')
    phone.locator('dialog a[href="/map"]').wait_for()
    phone.locator('dialog .close').click()

    # --- Interactive Web Mercator map: zoom, pan, recenter, cluster/pin click ---
    visit(phone,'/map','#imap')
    hud_before=phone.locator('#map-hud').inner_text()
    assert hud_before.startswith('Z'),hud_before
    z0=int(hud_before.split()[0][1:])
    phone.click('#zoom-in')
    hud_in=phone.locator('#map-hud').inner_text()
    assert int(hud_in.split()[0][1:])==z0+1,(hud_before,hud_in)
    phone.click('#zoom-out')
    hud_out=phone.locator('#map-hud').inner_text()
    assert int(hud_out.split()[0][1:])==z0,(hud_before,hud_out)
    phone.locator('#imap').scroll_into_view_if_needed()
    box=phone.locator('#imap').bounding_box()
    phone.mouse.move(box['x']+box['width']*0.15,box['y']+box['height']*0.2)
    phone.mouse.down()
    phone.mouse.move(box['x']+box['width']*0.75,box['y']+box['height']*0.7,steps=6)
    phone.mouse.up()
    hud_panned=phone.locator('#map-hud').inner_text()
    assert hud_panned!=hud_out,(hud_out,hud_panned)
    phone.click('#recenter')
    hud_reset=phone.locator('#map-hud').inner_text()
    assert hud_reset==hud_out,(hud_out,hud_reset)
    pin=phone.locator('#map-markers [data-group]').first
    if pin.count():
        is_cluster='cluster-pin' in (pin.get_attribute('class') or '')
        pin.click()
        if not is_cluster:
            phone.locator('dialog a[href^="/offer/"]').first.wait_for()
            phone.locator('dialog .close').click()

    # --- New login tabs: Email OTP, VK ID demo, Yandex ID demo (mobile 390x844) ---
    email_ctx=browser.new_context(viewport={'width':390,'height':844})
    email_page=email_ctx.new_page()
    email_page.set_default_timeout(5000)
    email_page.on('pageerror',lambda error:issues.append(str(error)))
    email_page.on('response',lambda response:issues.append(f'{response.status}: {response.url}') if response.status>=400 else None)
    visit(email_page,'/account','[data-auth-tab="email"]')
    email_page.click('[data-auth-tab="email"]')
    email_page.fill('#login-email [name=email]','e2e-user@takt.test')
    email_page.click('#login-email .accent')
    email_page.wait_for_selector('#verify-email')
    email_page.check('#verify-email [name=consent]')
    email_page.click('#verify-email .accent')
    email_page.wait_for_selector('#content')
    visit(email_page,'/account?tab=profile','#notify-prefs')
    email_page.click('#push-sub')
    email_page.click('#notify-log')
    email_page.locator('dialog').get_by_text('Журнал Email / Push').wait_for()
    email_page.locator('dialog .close').click()
    email_ctx.close()

    for prov in ('vk','yandex'):
        oauth_ctx=browser.new_context(viewport={'width':390,'height':844})
        oauth_page=oauth_ctx.new_page()
        oauth_page.set_default_timeout(5000)
        oauth_page.on('pageerror',lambda error:issues.append(str(error)))
        oauth_page.on('response',lambda response:issues.append(f'{response.status}: {response.url}') if response.status>=400 else None)
        visit(oauth_page,'/account',f'[data-oauth="{prov}"]')
        oauth_page.click(f'[data-oauth="{prov}"]')
        oauth_page.wait_for_selector('#oauth-demo')
        oauth_page.fill('#oauth-demo [name=external_id]',f'{prov}-e2e-1')
        oauth_page.check('#oauth-demo [name=consent]')
        oauth_page.click('#oauth-demo .accent')
        oauth_page.wait_for_selector('#content')
        oauth_ctx.close()

    # --- RBAC tab: create custom role, assign to user, verify scoped admin access ---
    visit(admin,'/admin?tab=roles','#new-role')
    admin.click('#new-role')
    admin.fill('#role-form [name=code]','e2e_auditor')
    admin.fill('#role-form [name=title]','E2E Аудитор')
    admin.check('#role-form [name=perm_pages]')
    admin.check('#role-form [name=perm_audit]')
    admin.click('#role-form .accent')
    admin.get_by_text('E2E Аудитор',exact=True).first.wait_for()

    visit(admin,'/admin?tab=users','[data-edit]')
    target_row=admin.locator('.row').filter(has_text='70000000009').first
    target_row.locator('[data-edit]').click()
    admin.select_option('#edit [name=custom_role]','e2e_auditor')
    admin.click('#edit .accent')
    target_row.filter(has_text='e2e_auditor').wait_for()

    auditor=login(browser,'70000000009')
    auditor.click('#sections')
    auditor.wait_for_selector('.mobile-menu-list a[href="/admin"]')
    visit(auditor,'/admin?tab=pages','.sidebar')
    assert auditor.locator('.sidebar a[href="/admin?tab=audit"]').count()==1
    assert auditor.locator('.sidebar a[href="/admin?tab=roles"]').count()==0
    visit(auditor,'/admin?tab=audit','.sidebar')
    auditor.context.close()

    # Clean up custom role assignment & role
    visit(admin,'/admin?tab=users','[data-edit]')
    target_row=admin.locator('.row').filter(has_text='70000000009').first
    target_row.locator('[data-edit]').click()
    admin.select_option('#edit [name=custom_role]','')
    with admin.expect_response('**/api/access'):
        admin.click('#edit .accent')
    admin.locator('dialog').wait_for(state='hidden')
    visit(admin,'/admin?tab=roles','[data-role-del="e2e_auditor"]')
    with admin.expect_response('**/api/role_delete'):
        admin.click('[data-role-del="e2e_auditor"]')
    admin.locator('[data-role-del="e2e_auditor"]').wait_for(state='detached')

    # --- Admin Catalog: multi-category filter chips, manual add, search, delete ---
    visit(admin,'/admin?tab=suggestions','[data-kind-filter="wheel"]')
    admin.click('[data-kind-filter="wheel"]')
    admin.locator('#found').get_by_text('BBS',exact=False).first.wait_for()
    admin.click('#add')
    admin.select_option('#edit [name=kind]','wheel')
    admin.fill('#edit [name=make]','E2EWheel')
    admin.fill('#edit [name=model]','Forged99')
    with admin.expect_response('**/api/model'):
        admin.click('#edit .accent')
    visit(admin,'/admin?tab=suggestions','#lookup')
    admin.select_option('#lookup [name=kind]','wheel')
    admin.fill('#lookup [name=q]','E2EWheel')
    admin.click('#lookup .accent')
    admin.locator('#found').get_by_text('E2EWheel Forged99',exact=True).wait_for()
    with admin.expect_response('**/api/model_delete'):
        admin.locator('#found [data-model-del]').first.click()
    admin.wait_for_selector('#lookup')

    # --- Tire/wheel calculator & conditional field rules on /category/tires ---
    visit(phone,'/category/tires','#tire-calc-btn')
    phone.click('#tire-calc-btn')
    phone.locator('#calc-out').get_by_text('Внешний диаметр:').wait_for()
    phone.locator('dialog .close').click()

    # --- Map layer switcher (Объявления / Организации и филиалы) ---
    visit(phone,'/map','[data-map-layer="companies"]')
    phone.click('[data-map-layer="companies"]')
    assert 'active' in (phone.locator('[data-map-layer="companies"]').get_attribute('class') or '')

    # --- Better-interface & desktop-to-mobile (390px + 1440px) checks ---
    visit(phone,'/','#finder')
    assert phone.locator('a.skip-link[href="#main"]').count()==1
    # Mobile inputs >= 16px (no iOS zoom) & >= 48px height
    inp_metrics=phone.evaluate('''() => {
      const el = document.querySelector('#finder input:not([type="hidden"])')
      const cs = getComputedStyle(el)
      return { fontSize: parseFloat(cs.fontSize), height: el.getBoundingClientRect().height }
    }''')
    assert inp_metrics['fontSize'] >= 16, inp_metrics
    assert inp_metrics['height'] >= 48, inp_metrics
    # Mobile touch targets >= 44x44
    for sel in ['#more', '.bottom a', '.card .heart', '.card .compare']:
        box=phone.locator(sel).first.bounding_box()
        assert box['width'] >= 44 and box['height'] >= 44, (sel, box)
    # Modal inert background + 56px mobile menu rows + focus restore
    phone.locator('#more').focus()
    phone.click('#more')
    phone.locator('dialog .mobile-menu-list a').first.wait_for()
    assert phone.evaluate('document.querySelector("main").inert === true')
    row_box=phone.locator('dialog .mobile-menu-list a').first.bounding_box()
    assert row_box['height'] >= 56, row_box
    phone.locator('dialog .close').click()
    assert phone.evaluate('document.querySelector("main").inert === false')
    assert phone.evaluate('document.activeElement?.id === "more"')
    # Desktop 1440px zero overflow across core routes
    storefront(admin)
    for dpath in ['/offer/1', '/map', '/catalog']:
        visit(admin, dpath)

    assert not issues,issues
    browser.close()
    print('OK: responsive SSR, mobile HUD/nav, interactive map, email/VK/Yandex login, RBAC, account, edit, WebSocket reconnect, checkout, dealer, CMS')
