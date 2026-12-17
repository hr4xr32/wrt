/** Moderation queues plus role-gated configuration editors for CMS operators. */
import {
  find,
  state,
  categoryOptions,
  screen,
  params,
  esc,
  button,
  submit,
  select,
  input,
  area,
  check,
  empty,
  modal,
  api,
  form,
  click,
  image,
  money,
  day,
  status,
} from './ui.js'
import { feedForm } from './workspace.js'

const tabs = {
  pending: 'Модерация',
  complaints: 'Жалобы',
  reviews: 'Отзывы',
  users: 'Пользователи',
  roles: 'Роли (RBAC)',
  categories: 'Категории',
  suggestions: 'Справочник',
  companies: 'Организации',
  plans: 'Тарифы',
  services: 'Услуги',
  promos: 'Промокоды',
  payments: 'Финансы',
  pages: 'Страницы',
  ads: 'Реклама',
  settings: 'Настройки и интеграции',
  audit: 'Журнал',
}
const actions = {
  categories: 'category',
  suggestions: 'model',
  plans: 'plan',
  services: 'service',
  pages: 'page',
  ads: 'ad',
  users: 'access',
}
const schema = {
  categories: {
    slug: 'Код URL',
    parent_slug: 'Родительская категория',
    title: 'Название',
    fields: 'Поля · JSON',
    field_rules: 'Условные правила полей · JSON',
    active_limit: 'Активных',
    period_limit: 'За 30 дней',
    vehicle: 'Транспорт',
    enabled: 'Показывать',
  },
  suggestions: {
    kind: 'Тип (car, bus, truck, special…)',
    make: 'Марка',
    model: 'Модель',
    aliases: 'Альтернативные названия',
    specs: 'Характеристики · JSON',
  },
  plans: {
    code: 'Код',
    title: 'Название',
    monthly: 'Цена в месяц',
    capacity: 'Объявления',
    seats: 'Сотрудники',
    branches: 'Филиалы',
    feed: 'Импорт',
    analytics: 'Статистика',
  },
  services: { code: 'Код', title: 'Название', price: 'Цена' },
  pages: {
    slug: 'Код URL',
    title: 'Заголовок',
    body: 'Текст страницы',
    menu: 'Ссылка в меню',
    indexed: 'Индексировать',
  },
  ads: { title: 'Текст', sponsor: 'Рекламодатель', url: 'Ссылка HTTPS', erid: 'ERID', placement: 'Слот', starts_at: 'Начало (ISO, опционально)', expires_at: 'Окончание (ISO, опционально)', active: 'Активна' },
  users: { role: 'Базовая роль', custom_role: 'Кастомная роль RBAC', days: 'Блокировка в днях · пусто — не менять, 0 снять, -1 навсегда' },
}
const numeric = ['active_limit', 'period_limit', 'monthly', 'capacity', 'seats', 'branches', 'price', 'days']
const flags = ['vehicle', 'enabled', 'feed', 'analytics', 'menu', 'indexed', 'active']
const promoScopes = { all: 'Услуги и подписки', services: 'Только услуги', plans: 'Только подписки' }
const catalogKinds = {
  car: 'Автомобили',
  motorcycle: 'Мотоциклы',
  moped: 'Мопеды и скутеры',
  truck: 'Грузовики',
  bus: 'Автобусы',
  van: 'Фургоны',
  special: 'Спецтехника',
  water: 'Водная техника',
  tire: 'Шины',
  wheel: 'Диски',
  part: 'Запчасти',
  service: 'Услуги',
}
function downloadFile(filename, mime, content) {
  const blob = new Blob([content], { type: mime })
  const a = document.createElement('a')
  a.href = URL.createObjectURL(blob)
  a.download = filename
  a.click()
  URL.revokeObjectURL(a.href)
}
const localTime = (date) => new Date(date).toLocaleString('ru')
function issuePromo() {
  modal(
    'Выпустить промокод',
    `<form id="issue-promo" class="stack">
      ${input('code', 'Код · латиница, цифры, дефис, подчёркивание', '', 'text', 'required minlength="3" maxlength="32" autocomplete="off"')}
      ${select('scope', 'Действует на', promoScopes, 'all', '')}
      ${input('percent', 'Скидка, %', 10, 'number', 'required min="1" max="99"')}
      ${input('starts_at', 'Начало · пусто — сразу', '', 'datetime-local')}
      ${input('expires_at', 'Окончание', '', 'datetime-local', 'required')}
      <small>Время местное. После выпуска условия нельзя изменить.</small>
      ${input('total_limit', 'Всего применений', 100, 'number', 'required min="1"')}
      ${input('per_user_limit', 'На пользователя', 1, 'number', 'required min="1"')}
      ${submit('Выпустить')}
    </form>`,
  )
  form('#issue-promo', async (fields) => {
    fields.starts_at = fields.starts_at ? new Date(fields.starts_at).toISOString() : null
    fields.expires_at = new Date(fields.expires_at).toISOString()
    await api('promo', fields)
    location.reload()
  })
}
function promoRow(item) {
  const code = esc(item.code)
  const remaining = item.total_limit - item.used - item.reserved
  const label = item.disabled_at ? 'Выключен' : item.expired ? 'Срок истёк' : item.scheduled ? 'Запланирован' : remaining ? 'Активен' : 'Лимит исчерпан'
  return `<div class="row"><strong class="grow">${code} · −${item.percent} %</strong><span class="tag">${label}</span></div>
    <p>${promoScopes[item.scope]} · ${localTime(item.starts_at)} — ${localTime(item.expires_at)}</p>
    <p>Использовано: ${item.used} · В резерве: ${item.reserved} · Осталось: ${remaining} из ${item.total_limit} · На пользователя: ${item.per_user_limit}</p>
    <div class="row">${button('История', `data-history="${code}"`, 'chip')}
    ${item.disabled_at || item.expired ? '' : button('Выключить', `data-disable-promo="${code}"`, 'chip')}</div>`
}
function discount(item) {
  return item.promo ? `<p>Промокод ${esc(item.promo)} · ${money(item.base_amount)} − ${money(item.discount)} = ${money(item.amount)}</p>` : ''
}
function configureFields(record) {
  const controls = [...record.controls]
  for (const [key, label] of [['description','Описание'],['vin','VIN']]) {
    if (key !== 'vin' || record.vehicle) controls.push({key,label,place:'off',required:record.inherited[key]?.required,listingOnly:true})
  }
  const fields = {...record.fields}
  const settings = {...record.form_settings}
  function row(field, index) {
    const locked = field.key === 'price' || field.key === 'city' || (record.vehicle && ['make','model','year'].includes(field.key))
    const searchable = !field.listingOnly
    const mandatory = !['seller_type','q'].includes(field.key)
    return `<div class="config-row" data-config="${esc(field.key)}"><b>${esc(field.label)}</b>
      ${searchable ? select('place'+index,`Поиск: ${field.label}`,{basic:'Основной',extra:'Расширенный',off:'Не показывать'},field.place,'') : '<small>Только при подаче</small>'}
      ${locked ? '<small>Обязательно</small>' : mandatory ? check('required'+index,'Обязательно',field.required) : '<small>Только поиск</small>'}</div>`
  }
  modal('Поиск и подача', `<form id="field-editor" class="stack"><b>${esc(record.titles.join(' › '))}</b>
    <p class="muted">Выберите, где показывать фильтр. «Обязательно» не даст продавцу пропустить поле. Скрытие из поиска не удаляет данные объявлений.</p>
    <details id="new-field"><summary>Добавить характеристику</summary><div class="formgrid">
      ${input('new_name','Название','','text','maxlength="48"')}${select('new_type','Тип',{text:'Текст',number:'Число',list:'Список'},'text','')}
      <label class="wide" hidden>Варианты через точку с запятой<input name="choices" placeholder="Лето; Зима"></label>
      ${button('Добавить в форму','id="append-field"')}</div></details>
    <div id="controls">${controls.map(row).join('')}</div>${submit('Сохранить настройки')}</form>`)
  const editor = find('#field-editor')
  const placements = new Map(controls.map((field,index) => [field.key, editor.elements['place'+index]]))
  const dependencies = [['make','model'],['model','f_Поколение']]
  for (const [target,rule] of Object.entries(record.rules)) dependencies.push(['f_'+rule.field,'f_'+target])
  function align(key, seen = new Set()) {
    if (seen.has(key)) return
    seen.add(key)
    for (const [parent,child] of dependencies) {
      const source = placements.get(parent), target = placements.get(child)
      if (!source || !target || source.selectedIndex <= target.selectedIndex) continue
      if (parent === key) { target.value = source.value; align(child,seen) }
      if (child === key) { source.value = target.value; align(parent,seen) }
    }
  }
  for (const [key,control] of placements) if (control) control.onchange = () => align(key)
  editor.elements.new_type.onchange = () => { editor.elements.choices.closest('label').hidden = editor.elements.new_type.value !== 'list' }
  click('#append-field', () => {
    const name = editor.elements.new_name.value.trim()
    const type = editor.elements.new_type.value
    const choices = [...new Set(editor.elements.choices.value.split(';').map(value=>value.trim()).filter(Boolean))]
    if (!name || controls.some(field=>field.label.toLowerCase() === name.toLowerCase())) throw new Error('Введите новое название поля')
    if (type === 'list' && !choices.length) throw new Error('Укажите варианты списка')
    const field = {key:'f_'+name,label:name,place:'extra',required:false}
    Object.defineProperty(fields,name,{value:type==='list' ? choices : type, enumerable:true})
    find('#controls').insertAdjacentHTML('afterbegin',row(field,controls.length))
    controls.push(field)
    editor.elements.new_name.value = editor.elements.choices.value = ''
    find('#new-field').open = false
    find('#controls select').focus()
  })
  form('#field-editor', async data => {
    if (data.new_name.trim()) throw new Error('Сначала нажмите «Добавить в форму»')
    controls.forEach((field,index) => {
      const place = data['place'+index] || 'off'
      const required = editor.elements['required'+index]?.checked ?? !!field.required
      if (place !== field.place || required !== !!field.required) settings[field.key] = {place,required}
    })
    const {controls: original, inherited, rules, ...category} = record
    await api('category',{...category,fields,form_settings:settings})
    location.reload()
  })
}

function edit(tab, record = {}, rows = []) {
  const fields = Object.entries(schema[tab])
    .map(([key, label]) => {
      if (flags.includes(key)) return check(key, label, record[key] ?? key !== 'vehicle')
      if (key === 'parent_slug') {
        if (['parts', 'tires'].includes(record.slug)) return ''
        const parents = rows.filter((item) => item.slug !== record.slug && !item.path?.includes(record.slug))
        return select(key, label, categoryOptions(parents), record.parent_slug, 'Верхний уровень')
      }
      if (key === 'placement')
        return select(
          key,
          label,
          { feed: 'Лента выдачи', home_banner: 'Баннер на главной', sidebar: 'Боковая панель' },
          record.placement || 'feed',
          '',
        )
      if (tab === 'suggestions' && key === 'kind')
        return select(key, 'Категория справочника', catalogKinds, record.kind || 'car', '')
      if (key === 'role')
        return select(
          key,
          label,
          { member: 'Пользователь', moderator: 'Модератор', admin: 'Администратор' },
          record.role,
          '',
        )
      if (key === 'custom_role') {
        const opts = Object.fromEntries((window.__allRoles || []).map((r) => [r.code, r.title]))
        return select(key, label, opts, record.custom_role || '', 'Без кастомной роли')
      }
      if (key === 'body') return area(key, label, record.body)
      if (['fields', 'field_rules', 'specs'].includes(key))
        return area(key, label, JSON.stringify(record[key] || {}, null, 2))
      return input(
        key,
        label,
        record[key] ?? '',
        numeric.includes(key) ? 'number' : 'text',
        ['slug', 'code'].includes(key) && record[key] ? 'readonly' : '',
      )
    })
    .join('')
  modal(
    tabs[tab],
    `<form id="edit" class="stack">${fields}${submit(tab === 'suggestions' ? 'Сохранить в каталоге' : 'Сохранить')}</form>`,
  )
  form('#edit', async (data) => {
    if (tab === 'users' && data.days === '') delete data.days
    for (const key of ['fields', 'field_rules', 'specs']) if (data[key] != null) data[key] = JSON.parse(data[key])
    await api(actions[tab], { ...data, id: record.id })
    location.reload()
  })
}
function row(tab, item, index) {
  const editButton = button('Изменить', `data-edit="${index}"`, 'chip')
  switch (tab) {
    case 'pending':
      return `<div class="row"><b>${esc(item.title)} · ${money(item.price)}</b><span>№ ${item.id} · ${esc(item.city)} · ${esc(item.vin)}</span></div><p>${esc(item.description)}</p><p class="muted">${esc(JSON.stringify(item.attrs))}</p><div class="row">${item.media.map((photo) => `<a href="/photo/${photo}/large" target="_blank"><img class="mini" src="/photo/${photo}/small" alt="Проверить фото"></a>`).join('')}</div><p class="row">${button('Опубликовать', `data-publish="${item.id}"`, 'button accent')}${button('Отклонить', `data-reject="${item.id}"`)}</p>`
    case 'complaints':
      return `<p>№ ${item.id} · ${esc(item.body)}</p><p>${esc(item.content)}</p>${item.listing ? `<a class="chip" href="/offer/${item.listing}">Объявление № ${item.listing}</a> ${button('Скрыть', `data-hide="${item.listing}"`, 'chip')}` : ''} ${button('Закрыть жалобу', `data-resolve="${item.id}"`, 'chip')}`
    case 'reviews':
      return `<p>Компания № ${item.company} · ${item.rating}/5 · ${esc(item.body)}</p>${button('Одобрить', `data-rate="${index}" data-approve`)} ${button('Удалить', `data-rate="${index}"`)}`
    case 'users':
      return `<div class="row"><b class="grow">${esc(item.name)} · ${esc(item.phone)}</b>${esc({admin:'Администратор',moderator:'Модератор',member:'Пользователь'}[item.role] || item.role)}${item.custom_role ? ` <span class="tag">${esc(item.custom_role)}</span>` : ''} ${item.blocked ? 'Заблокирован' : ''} ${item.id === state.user.id ? 'Вы' : editButton}</div>`
    case 'roles':
      return `<div class="row"><b class="grow">${esc(item.title)}</b><span class="tag">${esc(item.code)}</span>${button('Изменить', `data-role-edit="${index}"`, 'chip')}${button('Удалить', `data-role-del="${esc(item.code)}"`, 'chip')}</div><p class="muted">${(item.permissions || []).map(esc).join(', ') || 'нет прав'}</p>`
    case 'companies':
      return `<div class="row"><a class="grow" href="/company/${item.id}">${esc(item.name)} · ${esc(item.plan)} до ${day(item.valid_until)}</a>${button(item.enabled ? 'Отключить' : 'Включить', `data-company="${index}"`, 'chip')}</div>`
    case 'promos':
      return promoRow(item)
    case 'payments':
      return `<p>№ ${item.id} · ${item.provider} · ${esc(item.product)} · ${money(item.amount)} · ${item.state === 'pending' ? 'Ожидает оплаты' : status[item.state]}</p>${discount(item)}${item.state === 'paid' && item.issue ? `<p class="notice warning">${esc(item.issue)}</p>` : ''}${item.state === 'paid' && item.provider === 'demo' && (item.issue || ['extra', 'extra_pack', 'pack'].includes(item.product)) ? button(item.issue ? 'Вернуть оплату за неоказанную услугу' : 'Вернуть неиспользованный пакет', `data-refund="${item.id}"`, 'chip') : ''}`
    case 'audit':
      return `${new Date(item.at).toLocaleString('ru')} · ID ${item.actor} · ${esc(item.action)} · ${esc(item.subject)}`
    case 'ads':
      return `<div class="row"><b class="grow">${esc(item.title)}</b><span class="tag">${esc(item.placement || 'feed')}</span><span>Показы: ${item.impressions || 0} · Клики: ${item.clicks || 0}</span>${editButton}</div><p class="muted">${esc(item.sponsor)} · erid: ${esc(item.erid)}</p>`
    case 'categories':
      return `<div class="row"><b class="grow">${esc(item.titles?.join(' › ') || item.title)}</b>${item.enabled ? '' : '<span class="tag">Скрыта</span>'}<span class="muted">${esc(item.slug)}</span>${button('Поиск и подача', `data-configure="${index}"`, 'chip')}${editButton}</div>`
    default:
      return `<div class="row"><b class="grow">${esc(item.title || item.make + ' ' + item.model)}</b>${esc(item.slug || item.code || item.kind || item.erid)} ${editButton}</div>`
  }
}
export async function admin() {
  const data = await api('dashboard')
  window.__allRoles = data.all_roles || []
  const validPerms = data.valid_perms || []
  if (data.finance) {
    data.plans = state.plans
    data.services = state.services
  }
  const tab = params.get('tab') || Object.keys(tabs).find((k) => data[k]) || 'pending'
  if (!Object.hasOwn(tabs, tab) || !data[tab]) throw new Error('Недоступный раздел')
  const rows = Array.isArray(data[tab]) ? data[tab] : []
  const action = async (name, fields) => {
    await api(name, fields)
    location.reload()
  }
  let extra = ['categories', 'suggestions', 'pages', 'ads'].includes(tab)
    ? button('Добавить', 'id="add"', 'button accent')
    : ''
  if (tab === 'categories')
    extra = `<div class="row">${extra}${button('Экспорт JSON', 'id="export-cats"', 'chip')}</div><details><summary>Импортировать категории (JSON)</summary><form id="import-cats" class="stack"><label>Файл JSON<input type="file" name="file" accept=".json,application/json" required></label>${submit('Импортировать категории')}</form></details>`
  if (tab === 'suggestions') {
    const counts = data.catalog_counts || {}
    const totalModels = Object.values(counts).reduce((a, b) => a + Number(b || 0), 0)
    const chips = Object.entries(catalogKinds)
      .map(([k, label]) => button(`${label} (${counts[k] || 0})`, `data-kind-filter="${k}"`, 'chip'))
      .join('')
    extra = `<div class="row">${extra}${button('Экспорт CSV', 'data-cat-export="csv"', 'chip')}${button('Экспорт JSON', 'data-cat-export="json"', 'chip')}${button('Экспорт XML', 'data-cat-export="xml"', 'chip')}<span class="muted">Всего в справочнике: ${totalModels.toLocaleString('ru')}</span></div>
      <div class="row">${button('Все', 'data-kind-filter=""', 'chip active')}${chips}</div>
      <form id="lookup" class="row"><div class="grow">${input('q', 'Поиск марки или модели')}</div>${select('kind', 'Категория', catalogKinds, '', 'Все категории')}${submit('Найти')}</form>
      <div id="found"></div>
      <details><summary>Импортировать каталог (CSV / JSON / XML)</summary><small class="muted">Поля: kind, make, model, aliases, specs (JSON). До 5000 строк за один импорт.</small>${feedForm('feed', false)}<div class="row" style="margin-top:8px">${button('Поставить выбранный файл в фоновую очередь', 'id="queue-catalog"', 'chip')}</div></details>
      <h3>Предложения пользователей</h3>`
  }
  if (tab === 'roles') extra = button('Создать роль', 'id="new-role"', 'button accent')
  if (tab === 'promos')
    extra = `${button('Выпустить промокод', 'id="new-promo"', 'button accent')}<small>Счёт резервирует применение до оплаты или отказа. Возврат не восстанавливает лимит.</small>`
  if (tab === 'payments')
    extra = `<div class="columns">${Object.entries({
      revenue: 'Выручка',
      subscriptions: 'Подписки',
      services: 'Доп. услуги',
      order_commissions: 'Комиссия с заказов',
      expenses: 'Расходы на интеграции',
      receivables_open: 'Задолженность юрлиц',
      net_profit: 'Чистая прибыль',
      refunds: 'Возвраты',
      held: 'Оплачено без активации',
      pending: 'Ожидают оплаты',
    })
      .map(
        ([key, label]) =>
          `<p>${label}<strong class="metric">${key === 'pending' ? data.finance[key] : money(data.finance[key] || 0)}</strong></p>`,
      )
      .join('')}</div>
      <div class="row">${button('Добавить расход', 'id="add-expense"', 'button accent')}${button('Выставить задолженность', 'id="add-receivable"', 'chip')}${button('Запустить автопродление', 'id="auto-renew-tick"', 'chip')}${button('Экспорт CSV', 'id="export-finance"', 'chip')}</div>
      ${data.receivables?.length ? `<h3>Задолженности организаций</h3>${data.receivables.map((rec) => `<div class="item row"><span class="grow"><b>${esc(rec.company_name)}</b> · ${money(rec.paid_amount)} / ${money(rec.amount)} · до ${day(rec.due_at)} · <span class="tag">${esc(rec.status)}</span> ${esc(rec.note)}</span>${rec.status !== 'paid' ? button('Зачесть оплату', `data-pay-rec="${rec.id}"`, 'chip') : ''}${button('Удалить', `data-del-rec="${rec.id}"`, 'chip')}</div>`).join('')}` : ''}
      ${data.expenses?.length ? `<h3>Расходы на интеграции</h3>${data.expenses.map((exp) => `<div class="item row"><span class="grow">${day(exp.incurred_at)} · ${esc(exp.category)} · ${esc(exp.title)} · <b>${money(exp.amount)}</b></span>${button('Удалить', `data-del-expense="${exp.id}"`, 'chip')}</div>`).join('')}` : ''}
      <h3>Платежи</h3>`
  if (tab === 'settings') {
    const cfg = data.settings || {}
    const integ = data.integrations || {}
    extra = `<form id="cms-settings" class="stack">
      ${input('site_name', 'Название площадки', cfg.site_name || 'ТАКТ', 'text', 'required maxlength="60"')}
      ${input('yandex_metrika_id', 'ID счётчика Яндекс Метрики (только цифры)', cfg.yandex_metrika_id || '', 'text', 'maxlength="16" pattern="[0-9]*"')}
      ${input('support_email', 'Email поддержки', cfg.support_email || '', 'email', 'maxlength="120"')}
      ${input('support_phone', 'Телефон поддержки', cfg.support_phone || '', 'tel', 'maxlength="40"')}
      ${input('map_tile_url', 'URL тайлов карты (HTTPS, {z}/{x}/{y}, пусто — офлайн-схема)', cfg.map_tile_url || '', 'text', 'maxlength="500"')}
      ${input('map_attribution', 'Атрибуция карты', cfg.map_attribution || '', 'text', 'maxlength="200"')}
      ${input('order_commission_pct', 'Комиссия с заказов магазинов, % (0–30)', cfg.order_commission_pct || '3', 'number', 'min="0" max="30"')}
      ${submit('Сохранить настройки')}
    </form>
    <div class="row">${button('Переиндексировать поиск', 'id="reindex-search"', 'chip')}</div>
    <h3>Статус подключённых интеграций (из переменных окружения)</h3>
    <div class="columns">
      <div class="item"><b>Оплата</b><p>Активный шлюз: ${esc(integ.payment?.active || '—')}</p><p class="muted">ЮKassa: ${integ.payment?.yookassa ? 'ключ задан' : 'нет'} · Т-Банк: ${integ.payment?.tbank ? 'ключ задан' : 'нет'} · CloudPayments: ${integ.payment?.cloudpayments ? 'ключ задан' : 'нет'}</p></div>
      <div class="item"><b>SMS-шлюз</b><p>Активный шлюз: ${esc(integ.sms?.active || '—')}</p><p class="muted">SMS.RU: ${integ.sms?.sms_ru ? 'ключ задан' : 'нет'} · МТС Exolve: ${integ.sms?.mts_exolve ? 'ключ задан' : 'нет'}</p></div>
      <div class="item"><b>Карты и геокодер</b><p>Провайдер: ${esc(integ.geo?.active || '—')}</p><p class="muted">Ключ: ${integ.geo?.configured ? 'задан' : 'не задан'}</p></div>
      <div class="item"><b>Redis-кеш</b><p>${integ.redis?.configured ? (integ.redis?.connected ? 'Подключён' : 'Нет связи') : 'Не задан (fallback PostgreSQL)'}</p></div>
      <div class="item"><b>Поиск</b><p>Движок: ${esc(integ.search?.engine || 'postgres')}</p><p class="muted">${integ.search?.configured ? (integ.search?.connected ? 'Подключён' : 'Нет связи') : 'PostgreSQL pg_trgm'}</p></div>
      <div class="item"><b>Email / Web Push</b><p>Email: ${esc(integ.email?.active || 'disabled')} · VAPID: ${integ.push?.vapid_configured ? 'задан' : 'нет'}</p></div>
      <div class="item"><b>OAuth (VK / Яндекс)</b><p class="muted">Email: ${integ.oauth?.email_login ? 'ок' : 'нет'} · VK ID: ${integ.oauth?.vk_id ? 'ок' : 'нет'} · Яндекс ID: ${integ.oauth?.yandex_id ? 'ок' : 'нет'}</p></div>
    </div>
    <h3>Фоновая очередь воркеров (${(data.jobs || []).length})</h3>
    <div class="stack">${(data.jobs || []).slice(0, 15).map((j) => `<div class="item row"><span class="grow">#${j.id} · <b>${esc(j.kind)}</b> · попыток: ${j.attempts}</span><span class="tag">${esc(j.status)}</span></div>`).join('') || empty('Фоновых задач пока нет')}</div>`
  }
  screen.innerHTML = `<h1>Управление ТАКТ</h1><div class="layout"><nav class="panel sidebar">${Object.entries(
    tabs,
  )
    .filter(([key]) => data[key])
    .map(([key, title]) => `<a class="${key === tab ? 'active' : ''}" href="/admin?tab=${key}">${title}</a>`)
    .join(
      '',
    )}</nav><section class="panel"><h2>${tabs[tab]}</h2><div class="stack">${extra}</div>${tab === 'settings' ? '' : rows.map((record, index) => `<div class="item">${row(tab, record, index)}</div>`).join('') || empty('Записей нет')}</section></div>`
  click('#add', () => edit(tab, {}, rows))
  click('#new-promo', issuePromo)
  click('[data-disable-promo]', (node) => {
    const code = node.dataset.disablePromo
    modal(`Выключить ${code}?`, `<p>Включить снова нельзя. Уже выставленные счета сохранят скидку.</p>${button('Выключить', 'id="disable-promo"', 'button accent')}`)
    click('#disable-promo', () => action('promo_disable', { code }))
  })
  click('[data-history]', async (node) => {
    const code = node.dataset.history
    const items = await api('promo_history', { code })
    modal(`История · ${code}`, `<small>Последние 100 счетов</small>${items.map((item) => `<div class="item">
      <small>${localTime(item.at)} · ID пользователя ${item.uid} · № ${item.id}</small>
      <p>${esc(item.product)} ${item.company ? `· ${item.months} мес.` : ''} · ${item.state === 'pending' ? 'Ожидает оплаты' : status[item.state]}</p>
      ${discount(item)}</div>`).join('') || empty('Счетов ещё нет')}`)
  })
  click('[data-edit]', (node) => edit(tab, rows[node.dataset.edit], rows))
  click('[data-configure]', node => configureFields(rows[node.dataset.configure]))
  click('[data-publish]', (node) => action('transition', { id: node.dataset.publish, status: 'published' }))
  click('[data-hide]', (node) => action('transition', { id: node.dataset.hide, status: 'archived' }))
  click('[data-reject]', (node) => {
    modal(
      'Отклонить объявление',
      `<form class="stack" id="reject">${area('reason', 'Причина', '', 'required')}${submit('Отклонить')}</form>`,
    )
    form('#reject', (fields) =>
      action('transition', { ...fields, id: node.dataset.reject, status: 'rejected' }),
    )
  })
  click('[data-resolve]', (node) => action('resolve', { id: node.dataset.resolve }))
  click('[data-company]', (node) => {
    const item = rows[node.dataset.company]
    return action('company_status', { id: item.id, enabled: !item.enabled })
  })
  click('[data-rate]', (node) =>
    action('rate', { ...rows[node.dataset.rate], approve: node.hasAttribute('data-approve') }),
  )
  click('[data-refund]', (node) => action('refund', { id: node.dataset.refund }))
  click('#add-expense', () => {
    modal('Добавить расход на интеграцию', `<form id="new-expense" class="stack">
      ${select('category', 'Категория', { sms: 'SMS-рассылка', payment_fee: 'Комиссия эквайринга', maps: 'Карты и геокодер', hosting: 'Сервер и хранение', other: 'Прочее' }, 'sms', '')}
      ${input('title', 'Описание расхода', '', 'text', 'required maxlength="140"')}
      ${input('amount', 'Сумма, ₽', '', 'number', 'required min="1"')}
      ${submit('Записать')}
    </form>`)
    form('#new-expense', (fields) => action('expense', fields))
  })
  click('[data-del-expense]', (node) => action('expense', { id: node.dataset.delExpense, delete: true }))
  click('#auto-renew-tick', async () => {
    const res = await api('auto_renew_tick')
    modal('Автопродление подписок', `<p>Проверено компаний: <b>${res.checked}</b> · Продлено: <b>${res.renewed}</b></p>`)
  })
  click('#add-receivable', () => {
    modal('Новая задолженность организации', `<form id="new-rec" class="stack">
      ${input('company', 'ID организации', '', 'number', 'required min="1"')}
      ${input('amount', 'Сумма долга, ₽', '', 'number', 'required min="1"')}
      ${input('note', 'Основание / номер акта', '', 'text', 'maxlength="300"')}
      ${submit('Записать задолженность')}
    </form>`)
    form('#new-rec', (fields) => action('receivable', fields))
  })
  click('[data-pay-rec]', (node) => {
    modal('Зачесть оплату', `<form id="pay-rec" class="stack">${input('pay_amount', 'Оплаченная сумма, ₽', '', 'number', 'required min="1"')}${submit('Зачесть')}</form>`)
    form('#pay-rec', (fields) => action('receivable', { id: node.dataset.payRec, pay_amount: fields.pay_amount }))
  })
  click('[data-del-rec]', (node) => action('receivable', { id: node.dataset.delRec, delete: true }))
  click('#export-finance', async () => {
    const res = await api('finance_export')
    const blob = new Blob([res.csv], { type: 'text/csv;charset=utf-8' })
    const a = document.createElement('a')
    a.href = URL.createObjectURL(blob)
    a.download = 'takt-finance.csv'
    a.click()
    URL.revokeObjectURL(a.href)
  })
  form('#cms-settings', (fields) => action('settings', fields))
  click('#reindex-search', async () => {
    const res = await api('search_reindex')
    modal('Переиндексация', `<p>Движок: <b>${esc(res.engine)}</b> · проиндексировано записей: <b>${res.indexed}</b></p>`)
  })
  function roleModal(item = {}) {
    const chosen = new Set(item.permissions || [])
    modal(
      item.code ? `Роль: ${item.title}` : 'Новая роль RBAC',
      `<form id="role-form" class="stack">
        ${input('code', 'Код (латиница, цифры, _)', item.code || '', 'text', item.code ? 'readonly' : 'required')}
        ${input('title', 'Название роли', item.title || '', 'text', 'required maxlength="64"')}
        <div class="formgrid">${validPerms.map((p) => check('perm_' + p, p, chosen.has(p))).join('')}</div>
        ${submit('Сохранить роль')}
      </form>`,
    )
    form('#role-form', async (fields) => {
      const permissions = validPerms.filter((p) => fields['perm_' + p])
      await api('role', { code: fields.code, title: fields.title, permissions })
      location.reload()
    })
  }
  click('#new-role', () => roleModal())
  click('[data-role-edit]', (node) => roleModal(rows[node.dataset.roleEdit]))
  click('[data-role-del]', (node) => action('role_delete', { code: node.dataset.roleDel }))
  form('#feed', async (fields, node) =>
    action('catalog_import', { ...fields, payload: await find('[type=file]', node).files[0].text() }),
  )
  click('#queue-catalog', async () => {
    const formEl = find('#feed')
    const file = find('[type=file]', formEl)?.files?.[0]
    if (!file) throw new Error('Сначала выберите файл каталога')
    const format = find('[name=format]', formEl)?.value || 'csv'
    const res = await api('job_enqueue', { kind: 'catalog_import', payload: { format, payload: await file.text() } })
    modal('Фоновая задача создана', `<p>Задача <b>#${res.id}</b> поставлена в очередь воркера (${esc(res.status)}). Статус доступен в разделе «Настройки и интеграции».</p>`)
  })
  async function runLookup(fields) {
    const items = await api('models', fields)
    find('#found').innerHTML =
      items
        .map(
          (item, index) =>
            `<div class="item row"><b class="grow">${esc(item.make + ' ' + item.model)}</b><span class="tag">${esc(catalogKinds[item.kind] || item.kind)}</span>${button('Изменить', `data-found="${index}"`, 'chip')}${button('Удалить', `data-model-del="${item.id}"`, 'chip')}</div>`,
        )
        .join('') || empty('Нет совпадений')
    click('[data-found]', (node) => edit(tab, items[node.dataset.found]))
    click('[data-model-del]', (node) => action('model_delete', { id: node.dataset.modelDel }))
  }
  form('#lookup', runLookup)
  click('[data-kind-filter]', (node) => {
    const kind = node.dataset.kindFilter || ''
    const sel = find('#lookup [name=kind]')
    if (sel) sel.value = kind
    const q = find('#lookup [name=q]')?.value || ''
    runLookup({ kind, q })
  })
  click('[data-cat-export]', async (node) => {
    const format = node.dataset.catExport
    const kind = find('#lookup [name=kind]')?.value || ''
    const q = find('#lookup [name=q]')?.value || ''
    const res = await api('catalog_export', { format, kind, q })
    downloadFile(res.filename, res.mime, res.content)
  })
  click('#export-cats', async () => {
    const res = await api('categories_export')
    downloadFile(res.filename, res.mime, res.content)
  })
  form('#import-cats', async (_fields, node) => {
    const file = find('[type=file]', node).files[0]
    await action('categories_import', { payload: await file.text() })
  })
}
