/** Listing editor, personal dashboard, organization staff, feeds and seller analytics. */
import {
  find,
  all,
  screen,
  state,
  params,
  esc,
  icon,
  money,
  day,
  image,
  status,
  button,
  submit,
  input,
  area,
  select,
  check,
  specs,
  applyFieldRules,
  category,
  isProduct,
  categoryOptions,
  empty,
  path,
  modal,
  dialog,
  toast,
  api,
  click,
  on,
  form,
  roles,
} from './ui.js'
import { suggest, propose } from './market.js'
import { photoEditor, upload } from './photos.js'
import { versionPicker } from './versions.js'

function nav(active) {
  const links = [
    ['/account', 'Мои объявления'],
    ['/account?tab=garage', 'Мой гараж'],
    ['/account?tab=profile', 'Профиль'],
    ['/messages', 'Сообщения'],
    ['/orders', 'Заказы'],
    ['/account?tab=searches', 'Мои поиски'],
    ['/account?tab=alerts', 'Уведомления'],
    ['/billing', 'Тарифы и счета'],
    ...state.firms.map((firm) => ['/office?company=' + firm.id, firm.name]),
    ['/office', '+ Организация'],
  ]
  if (state.user.role !== 'member' || state.user.custom_role) links.push(['/admin', 'Управление CMS'])
  return `<nav class="sidebar panel">${links.map(([url, title]) => `<a href="${url}" class="${url === active ? 'active' : ''}">${esc(title)}</a>`).join('')}</nav>`
}
function wrap(active, title, body) {
  screen.innerHTML = `<h1>${esc(title)}</h1><div class="layout">${nav(active)}<div class="stack" id="content">${body}</div></div>`
}
const heading = (item) => `${esc(item.title)} · ${money(item.price)}`
function inventory(items, company = '') {
  const rows = items
    .map(
      (item) =>
        `<div target="${item.id}" class="item"><div class="row">${company ? `<input type="checkbox" aria-label="Выбрать" data-bulk="${item.id}">` : ''}<img class="mini" alt="" src="${image(item)}"><div class="grow"><strong>${item.status === 'published' ? `<a href="/offer/${item.id}">${heading(item)}</a>` : heading(item)}</strong><p class="muted">№ ${item.id} · ${status[item.status]} · ${item.views} просмотров · ${item.contacts} контактов · остаток ${item.stock}</p>${item.reason ? `<p class="danger">${esc(item.reason)}</p>` : ''}</div></div><div class="row"><a class="chip" href="/sell?id=${item.id}&company=${company}">Изменить</a>${button('Дублировать', `data-clone="${item.id}"`, 'chip')}${button('История', `data-history="${item.id}"`, 'chip')}${item.status === 'published' ? `<a class="chip" href="/billing?listing=${item.id}">Продвинуть</a>${button('Продано', `data-change="sold" data-id="${item.id}"`, 'chip')}` : ''}${!['archived', 'sold'].includes(item.status) ? button('В архив', `data-change="archived" data-id="${item.id}"`, 'chip') : ''}</div></div>`,
    )
    .join('')
  return `<div class="panel"><div class="row"><a class="button accent" href="/sell?company=${company}">${icon('plus')}Новое объявление</a>${company && items.length ? button('Архивировать выбранные', 'id="archive"') : ''}</div>${rows || empty('Здесь появятся ваши объявления и черновики')}</div>`
}
function bindInventory(company) {
  click('[data-clone]', async (node) => {
    const res = await api('clone', { id: node.dataset.clone })
    location.assign(`/sell?id=${res.id}&company=${company || ''}`)
  })
  click('[data-change]', async (node) => {
    await api('transition', { id: node.dataset.id, status: node.dataset.change })
    location.reload()
  })
  click('[data-history]', async (node) => {
    const rows = await api('history', { id: node.dataset.history })
    modal(
      'История изменений',
      rows
        .map(
          (item) =>
            `<div class="item">${day(item.updated)} · ${status[item.status]}<p>${heading(item)}</p></div>`,
        )
        .join('') || empty('Изменений нет'),
    )
  })
  click('#archive', async () => {
    const ids = all('[data-bulk]:checked').map((node) => +node.dataset.bulk)
    if (!ids.length) throw new Error('Выберите позиции')
    await api('bulk', { ids, company })
    location.reload()
  })
}
export async function account() {
  const user = state.user,
    tab = params.get('tab'),
    url = '/account?tab=' + tab
  if (tab === 'profile') {
    wrap(
      url,
      'Настройки профиля',
      `<form class="panel stack" id="profile">${input('name', 'Имя', user.name)}${input('email', 'Электронная почта', user.email, 'email')}${check('marketing', 'Получать рекламные предложения', user.marketing)}${submit('Сохранить')}</form>
<div class="panel stack">
  <h3>Уведомления Email и Web Push</h3>
  <form id="notify-prefs" class="stack">
    ${check('email_alerts', 'Получать уведомления на email', user.email_alerts ?? true)}
    ${check('push_alerts', 'Получать Push-уведомления в браузере', user.push_alerts ?? true)}
    ${submit('Сохранить каналы')}
  </form>
  <div class="row">${button(state.demo ? 'Тестовая подписка' : 'Подписаться на Web Push', 'id="push-sub"', 'chip')}${button('Отписаться', 'id="push-remove"', 'chip')}${button('Журнал отправок', 'id="notify-log"', 'chip')}</div>
  ${state.demo ? '<small>Демо: сообщения сохраняются в журнале без отправки.</small>' : !state.push_key ? '<small>Для отправки нужен шлюз Web Push. Обратитесь к администратору.</small>' : ''}
</div>
<div class="panel row">${button('Скачать мои данные (152-ФЗ)', 'id="export-data"', 'ghost')}${button('Выйти из аккаунта', 'id="logout"')}${button('Удалить аккаунт', 'id="delete"', 'danger')}</div>`,
    )
    form('#notify-prefs', async (fields) => {
      await api('notify_prefs', fields)
      toast('Настройки уведомлений сохранены')
    })
    find('#push-sub').disabled = !state.demo && !state.push_key
    click('#push-sub,#push-remove', async (node) => {
      const remove = node.id === 'push-remove'
      let subscription
      if (!state.demo) {
        if (!('serviceWorker' in navigator && 'PushManager' in window)) throw new Error('Откройте сайт по HTTPS в браузере с поддержкой Web Push.')
        const registration = await navigator.serviceWorker.register('/assets/sw.js')
        subscription = await registration.pushManager.getSubscription()
        if (!subscription && remove) return toast('На этом устройстве нет подписки')
        if (!subscription) {
          const key = atob(state.push_key.replace(/-/g, '+').replace(/_/g, '/'))
          try {
            subscription = await registration.pushManager.subscribe({
              userVisibleOnly: true, applicationServerKey: Uint8Array.from(key, char => char.charCodeAt(0)),
            })
          } catch {
            throw new Error('Разрешите уведомления для сайта и повторите подписку.')
          }
        }
      }
      const endpoint = subscription?.endpoint || `${location.origin}/push/demo-${state.user.id}`
      if (remove) {
        await api('push_unsubscribe', { endpoint })
        await subscription?.unsubscribe()
        return toast('Подписка отключена')
      }
      await api('push_subscribe', { endpoint, ...subscription?.toJSON().keys })
      toast(state.demo ? 'Тестовая подписка сохранена' : 'Уведомления подключены')
    })
    click('#notify-log', async () => {
      const log = await api('notification_log')
      const labels = {sent:'Принято шлюзом', queued:state.demo?'Тестовая запись':'В очереди', sending:'Отправляется', cancelled:'Отменено', failed:'Ошибка доставки'}
      modal(
        'Журнал Email / Push',
        `<p class="muted">Активных Push-подписок: ${log.push_subscriptions}</p>` +
          (log.items.map((row) => `<div class="item"><b>${esc(row.channel.toUpperCase())}</b> · ${esc(labels[row.status] || row.status)} · ${esc(row.recipient)}<p>${esc(row.body)}</p><small>${day(row.at)} · Попыток: ${row.attempts}</small></div>`).join('') || empty('Отправок пока нет')),
      )
    })
    form('#profile', async (fields) => {
      await api('profile', fields)
      location.reload()
    })
    click('#export-data', async () => {
      const bundle = await api('export_data')
      const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: 'application/json' })
      const a = document.createElement('a')
      a.href = URL.createObjectURL(blob)
      a.download = 'takt-personal-data.json'
      a.click()
      URL.revokeObjectURL(a.href)
      toast('Архив персональных данных сформирован')
    })
    click('#logout', async () => {
      await api('logout')
      location.replace('/')
    })
    click('#delete', () => {
      modal(
        'Удаление профиля',
        `<form class="stack" id="confirm"><p>Ваши объявления и организации будут скрыты. Данные заказов и переписка сохранятся.</p>${input('confirm', 'Введите УДАЛИТЬ')}${submit('Удалить аккаунт', 'button')}</form>`,
      )
      form('#confirm', async (data) => {
        await api('delete_account', data)
        location.replace('/')
      })
    })
  } else if (tab === 'garage') {
    const vehicles = state.garage.map((vehicle) => `<div class="item row">
      <strong class="grow">${esc(vehicle.make)} ${esc(vehicle.model)}</strong>
      <a class="chip" href="/category/parts?fits=${vehicle.id}">Запчасти</a>
      <a class="chip" href="/category/tires?fits=${vehicle.id}">Колёса</a>
      ${button('Убрать', `data-remove-model="${vehicle.id}"`, 'ghost')}</div>`).join('')
    wrap(url, 'Мой гараж', `<section class="panel"><div class="row"><b class="grow">Модели · ${state.garage.length} / 20</b><a href="/catalog" class="button accent">Добавить из каталога</a></div>
      <p class="muted">Подбор по связям из объявлений. Перед покупкой уточните у продавца год, комплектацию и артикул.</p>
      ${vehicles || empty('Сохраните модель из каталога, чтобы подбирать к ней запчасти и колёса.')}</section>`)
    click('[data-remove-model]', async (node) => {
      await api('garage', { model: node.dataset.removeModel, remove: true })
      location.reload()
    })
  } else if (tab === 'alerts') {
    wrap(
      url,
      'Уведомления',
      `<div class="panel">${state.alerts.map((alert) => `<p class="item"><a href="${esc(alert.link)}">${esc(alert.body)}</a> · ${day(alert.at)}</p>`).join('') || empty()}</div>`,
    )
    await api('alerts')
  } else if (tab === 'searches') {
    const recent = JSON.parse(localStorage.getItem('queries') || '[]').filter((link) =>
      link.startsWith('/search?'),
    )
    wrap(
      url,
      'Мои поиски',
      `<div class="panel"><h3>Подписки</h3>${
        state.searches.map(row => ({ ...row, filters: Object.fromEntries(Object.entries(row.filters).filter(([key]) =>
          !['term', 'ceiling', 'floor', 'start', 'end', 'mileage', 'vehicle', 'vehicle_year', 'center_lat', 'center_lon', 'radius_km'].includes(key))) }))
          .map(
            (row) =>
              `<div class="item row"><a class="grow" href="${esc(path('/search', row.filters))}">${esc(
                Object.entries(row.filters)
                  .filter(([key, val]) => val && !['term', 'ceiling', 'sort'].includes(key))
                  .map(([, val]) => category(val)?.title || val)
                  .join(' · ') || 'Все предложения',
              )}</a>${button('Удалить', `data-remove="${row.id}"`, 'chip')}</div>`,
          )
          .join('') || empty()
      }<h2>История на этом устройстве</h2>${recent.map((link) => `<p><a href="${esc(link)}">${esc([...new URL(link, location.origin).searchParams.values()].join(' · '))}</a></p>`).join('') || empty()}</div>`,
    )
    click('[data-remove]', async (node) => {
      await api('unsubscribe', { id: node.dataset.remove })
      location.reload()
    })
  } else {
    wrap('/account', user.name, inventory(await api('mine')))
    bindInventory()
  }
}
export async function sell() {
  const company = +params.get('company') || null
  const id = +params.get('id'),
    copy = +params.get('copy')
  let item = {}
  if (id || copy) {
    const items = company ? (await api('office', { company })).items : await api('mine')
    item = items?.find((row) => row.id === (id || copy))
    if (!item) throw new Error('Объявление недоступно')
  }
  const cat = item.category ? category(item.category) : state.categories[0]
  if (!cat) throw new Error('Категория недоступна. Обратитесь к администратору.')
  const firms = state.firms.filter((firm) => firm.access !== 'support')
  screen.innerHTML = `<div class="narrow"><h1>${id ? 'Изменить объявление' : 'Подать объявление'}</h1><form class="stack" id="publish"><div class="panel formgrid">${select('category', 'Категория', categoryOptions(state.categories), cat.slug, '')}${select('company', 'От чьего имени', Object.fromEntries(firms.map((firm) => [firm.id, firm.name])), company || '', 'Лично', id ? 'disabled' : '')}<div class="wide">${input('title', 'Название объявления', item.title, 'text', 'required maxlength="140"')}</div>${input('make', 'Марка / производитель', item.make)}${input('model', 'Модель', item.model)}<div class="wide row"><small>Нет в списке? Введите название вручную.</small>${button('Предложить модель', 'id="suggest-model"', 'chip')}</div><div class="formgrid wide" id="vehicle">${input('year', 'Год', item.year, 'number')}${input('km', 'Пробег, км', item.km, 'number')}${input('vin', 'VIN · не публикуется', copy ? '' : item.vin)}</div></div><div class="panel"><h3>Характеристики</h3><div class="formgrid" id="specs"></div></div><div class="panel" id="photos"></div><div class="panel formgrid">${area('description', 'Описание', item.description)}${input('price', 'Цена, ₽', item.price, 'number', 'min="0"')}${input('stock', 'В наличии', item.stock ?? 1, 'number', 'min="0"')}${input('city', 'Город', item.city)}<p class="muted">Контакты: чат и телефон профиля. Для карты укажите примерные координаты, не домашний адрес.</p>${input('lat', 'Широта', item.lat, 'number', 'step="any"')}${input('lon', 'Долгота', item.lon, 'number', 'step="any"')}<div class="wide muted" id="limits"></div><div class="row wide">${submit('Отправить на проверку')}${submit('В черновики', 'ghost draft')}</div></div></form></div>`
  const categoryField = find('#publish [name=category]')
  categoryField.setAttribute('aria-describedby', 'category-path')
  categoryField.insertAdjacentHTML('afterend', '<small id="category-path"></small>')
  function fields() {
    const current = category(find('[name=category]').value)
    find('#category-path').textContent = current.titles.length > 1 ? current.titles.join(' › ') : ''
    find('#vehicle').hidden = !current.vehicle
    find('#pick-version').hidden = current.slug !== 'cars'
    const previous = Object.fromEntries(new FormData(find('#publish')))
    const attrs = Object.fromEntries(Object.keys(current.fields).map((key) => [key, previous[`attr_${key}`] ?? item.attrs?.[key]]))
    find('#specs').innerHTML = specs(current, attrs, 'attr_')
    applyFieldRules(find('#specs'), current, 'attr_')
    find('#limits').textContent =
      `Бесплатно для частных продавцов: ${current.active_limit} активных, до ${current.period_limit} за 30 дней. При превышении используется оплаченная публикация.`
  }
  const fitments =
    item.id && isProduct(item.category)
      ? await api('compatibility', { listing: item.id })
      : []
  find('#specs').insertAdjacentHTML('afterend', '<div id="fitment" class="stack"></div>')
  function compatibility() {
    const panel = find('#fitment')
    panel.hidden = !isProduct(find('[name=category]').value)
    const fmtFit = (m) => {
      const parts = [`${m.make} ${m.model}`]
      if (m.year_from || m.year_to) parts.push(`${m.year_from || ''}–${m.year_to || ''}`)
      if (m.engine) parts.push(m.engine)
      if (m.axle) parts.push({ front: 'передн.', rear: 'задн.', all: 'все оси' }[m.axle] || m.axle)
      return parts.join(' · ')
    }
    panel.innerHTML = `<h3>Подходит к моделям (применяемость)</h3><div class="row">${fitments.map((model, index) => button(esc(fmtFit(model)) + ' ×', `data-unfit="${index}"`, 'chip')).join('')}${button('Добавить модель', 'id="add-model"')}</div>`
    click('[data-unfit]', (node) => {
      fitments.splice(+node.dataset.unfit, 1)
      compatibility()
    })
    click('#add-model', () => {
      modal(
        'Расширенная применяемость',
        `<form id="fit" class="stack">${input('q', 'Марка и модель')}<div class="formgrid">${input('year_from', 'Год от', '', 'number')}${input('year_to', 'Год до', '', 'number')}${input('engine', 'Двигатель (напр. 1.6 16V)')}${select('axle', 'Ось', { front: 'Передняя', rear: 'Задняя', all: 'Все оси' }, '', 'Любая')}</div>${submit('Найти')}</form><div id="matches"></div>`,
      )
      form('#fit', async (data) => {
        const found = await api('models', { q: data.q })
        find('#matches').innerHTML =
          found
            .map(
              (model, index) =>
                `<p>${button(esc(model.make + ' ' + model.model + ' · ' + model.kind), `data-fit="${index}"`, 'chip')}</p>`,
            )
            .join('') || empty('Модель не найдена')
        click('[data-fit]', (node) => {
          const current = {
            ...found[node.dataset.fit],
            year_from: data.year_from ? +data.year_from : null,
            year_to: data.year_to ? +data.year_to : null,
            engine: data.engine || '',
            axle: data.axle || '',
          }
          if (!fitments.some((other) => other.id === current.id)) fitments.push(current)
          dialog.close()
          compatibility()
        })
      })
    })
  }
  versionPicker(find('#vehicle'))
  fields()
  compatibility()
  on('[name=category]', 'change', () => {
    fields()
    compatibility()
  })
  suggest(find('#publish'))
  click('#suggest-model', propose)
  find('#limits').insertAdjacentHTML('beforebegin', button('Определить координаты города', 'id="geocode"'))
  click('#geocode', async () => {
    const point = await api('geocode', { address: find('[name=city]').value })
    find('[name=lat]').value = point.lat
    find('[name=lon]').value = point.lon
    toast('Проверьте координаты перед публикацией')
  })
  const photoIds = photoEditor(find('#photos'), copy ? [] : item.media || [])
  if (copy && item.media?.length) find('#photos').insertAdjacentHTML('beforebegin', '<p class="muted">Для копии добавьте фотографии нового товара.</p>')
  form('#publish', async (fields, node, sender) => {
    const attrs = Object.fromEntries(
      Object.entries(fields)
        .filter(([key, val]) => key.startsWith('attr_') && val)
        .map(([key, val]) => [key.slice(5), val]),
    )
    const firm = id ? company : fields.company || null
    const data = {
      ...fields,
      id: id || null,
      company: firm,
      attrs,
      media: photoIds(),
      status: sender?.classList.contains('draft') ? 'draft' : 'pending',
    }
    data.fits = fitments.map((model) => model.id)
    data.fitment_details = fitments.map((m) => ({
      model_id: m.id,
      version_id: m.version_id || null,
      year_from: m.year_from || null,
      year_to: m.year_to || null,
      engine: m.engine || '',
      axle: m.axle || '',
    }))
    if (!category(fields.category).vehicle) Object.assign(data, { vin: '', year: null, km: null })
    await api('save', data)
    location.assign(firm ? '/office?company=' + firm : '/account')
  })
}
export const feedForm = (id, stock = true) =>
  `<form id="${id}" class="stack">${select('format', 'Формат', { csv: 'CSV', json: 'JSON', xml: 'XML' }, 'csv', '')}<label>Файл UTF-8<input type="file" required accept=".csv,.json,.xml"></label>${stock ? check('sync', 'Полный снимок: архивировать отсутствующие позиции фида') : ''}<small>${stock ? 'external, category, title, city, price, stock, make, model, year, km' : 'kind, make, model, aliases, specs'} · до 2000 строк</small>${submit('Импортировать')}</form>`
export function organizationEditor(firm = {}) {
  const info = firm.profile || {}
  return `<form class="panel stack" id="organization">${!firm.id ? select('kind', 'Тип организации', { dealer: roles.dealer, shop: roles.shop, service: roles.service }, 'dealer', '') : ''}${input('name', 'Название', firm.name, 'text', 'required')}${area('about', 'О компании', info.about)}${input('phone', 'Контактный телефон', info.phone)}${input('address', 'Основной адрес', info.address)}<div class="formgrid">${input('lat', 'Широта на карте', firm.lat ?? '', 'number', 'step="any"')}${input('lon', 'Долгота на карте', firm.lon ?? '', 'number', 'step="any"')}${input('parent_company_id', 'ID головной сети (опционально)', firm.parent_company_id ?? '', 'number')}</div>${area('branches', 'Филиалы · по одному на строку', info.branches)}${area('branches_geo', 'Гео-филиалы (JSON: [{"name","address","lat","lon"}])', JSON.stringify(firm.branches_geo || [], null, 2))}${input('hours', 'Часы работы', info.hours)}${area('special', 'Спецпредложения', info.special)}<label>Логотип<input type="file" name="logo" accept="image/*"></label><label>Обложка<input type="file" name="cover" accept="image/*"></label>${submit(firm.id ? 'Сохранить' : 'Создать · пробные 14 дней')}</form>`
}
export async function office() {
  const company = +params.get('company')
  const firm = company ? await api('office', { company }) : {}
  if (!company) wrap('/office', 'Новая организация', organizationEditor())
  else {
    const owner = firm.access === 'owner',
      support = firm.access === 'support',
      stats = firm.stats
    const tabs = {
      items: 'Остатки',
      insights: 'Клиенты и аналитика',
      team: 'Сотрудники',
      ...(firm.feed && !support ? { feed: 'Импорт' } : {}),
      ...(owner ? { settings: 'Настройки' } : {}),
    }
    const tab = params.get('tab') || 'items'
    const intro = `<div class="panel"><div class="row"><b>${esc(firm.title)} · ${firm.trial ? 'Пробный период' : 'Подписка'} до ${day(firm.valid_until)}</b><a class="chip" href="/company/${company}">Страница компании ↗</a>${owner ? `<a class="chip" href="/billing?company=${company}">Сменить тариф</a>` : ''}<a class="chip" href="/messages">Диалоги</a></div><p>Опубликовано ${stats.active} из ${firm.capacity}</p><div class="meter"><span style="width:${Math.min(100, (100 * stats.active) / Math.max(1, firm.capacity))}%"></span></div>${firm.analytics ? `<div class="columns"><p>Просмотры <b class="metric">${stats.views}</b></p><p>Контакты <b class="metric">${stats.contacts}</b></p><p>Остаток <b class="metric">${stats.stock}</b></p></div>` : ''}</div><div class="row">${Object.entries(
      tabs,
    )
      .map(
        ([key, label]) =>
          `<a href="/office?company=${company}&tab=${key}" class="chip ${key === tab ? 'active' : ''}">${label}</a>`,
      )
      .join('')}</div>`
    let body = ''
    if (tab === 'insights') body = '<section id="insights" class="stack"></section>'
    else if (tab === 'team')
      body = `<section class="panel">${firm.team.map((person) => `<div class="item row"><b>${esc(person.name)}</b>${{ owner: 'Владелец', editor: 'Редактор', support: 'Поддержка' }[person.access]}${owner && person.access !== 'owner' ? button('Убрать', `data-remove="${person.uid}"`, 'chip') : ''}</div>`).join('')}${owner ? `<form class="stack" id="staff">${input('phone', 'Телефон зарегистрированного сотрудника · 7XXXXXXXXXX')}${select('access', 'Права', { editor: 'Объявления и чаты', support: 'Только поддержка' }, 'editor', '')}${submit('Добавить или изменить')}</form>` : ''}</section>`
    else if (tab === 'settings' && owner) body = organizationEditor(firm)
    else if (tab === 'feed' && firm.feed && !support)
      body = `<section class="panel">${feedForm('import')}<div class="row" style="margin-top:8px">${button('Поставить фид в фоновую очередь', 'id="queue-feed"', 'chip')}${button('Статус очереди', 'id="show-jobs"', 'chip')}</div><h2>История загрузок</h2>${firm.imports.map((run) => `<div class="item">${day(run.at)} · ${esc(run.format)} · ${run.report.error ? esc(run.report.error) + button('Повторить', `data-retry="${run.id}"`, 'chip') : `Обработано: ${run.report.count}, архив: ${run.report.archived}`}</div>`).join('')}</section>`
    else
      body = support
        ? '<a class="button" href="/messages">Перейти к переписке</a>'
        : inventory(firm.items, company)
    wrap('/office?company=' + company, firm.name, intro + body)
    if (tab === 'insights') await (await import('./analytics.js')).insights(firm, find('#insights'))
    if (tab === 'feed' && firm.feed && owner) {
      find('#content').insertAdjacentHTML('beforeend','<section id="sync-panel" class="panel stack"></section>')
      await (await import('./sync.js')).syncPanel(company, find('#sync-panel'))
    }
    bindInventory(company)
    form('#staff', async (data) => {
      await api('member', { ...data, company })
      location.reload()
    })
    click('[data-remove]', async (node) => {
      await api('member', { company, remove: node.dataset.remove })
      location.reload()
    })
    form('#import', async (data, node) => {
      const payload = await find('[type=file]', node).files[0].text()
      await api('import', { ...data, payload, company })
      location.reload()
    })
    click('#queue-feed', async () => {
      const node = find('#import')
      const file = find('[type=file]', node)?.files?.[0]
      if (!file) throw new Error('Сначала выберите файл фида')
      const format = find('[name=format]', node)?.value || 'csv'
      const sync = !!find('[name=sync]', node)?.checked
      const res = await api('job_enqueue', { kind: 'feed_import', company, payload: { format, payload: await file.text(), sync } })
      toast(`Фид поставлен в фоновую очередь (#${res.id})`)
    })
    click('#show-jobs', async () => {
      const list = await api('jobs')
      modal('Фоновая очередь задач', list.map((j) => `<div class="item row"><span class="grow">#${j.id} · ${esc(j.kind)} · попыток: ${j.attempts}</span><span class="tag">${esc(j.status)}</span></div>`).join('') || empty('Задач нет'))
    })
    click('[data-retry]', async (node) => {
      await api('retry', { id: node.dataset.retry, company })
      location.reload()
    })
  }
  form('#organization', async (data) => {
    for (const name of ['logo', 'cover'])
      data[name] = data[name].size ? (await upload(data[name])).id : firm.profile?.[name] || ''
    const result = await api('organization', { company: company || null, ...data })
    location.assign('/office?company=' + result.company)
  })
}
