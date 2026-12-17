/** Shared browser contracts for the storefront and CMS: catalogKinds, category paths, escaped rendering and API calls. */
export const find = (selector, root = document) => root.querySelector(selector)
export const all = (selector, root = document) => [...root.querySelectorAll(selector)]
export const page = JSON.parse(find('#payload').textContent)
export const params = new URLSearchParams(location.search)
export const state = {}
export const catalogKinds = {
  car: 'Автомобили', motorcycle: 'Мотоциклы', moped: 'Мопеды и скутеры', truck: 'Грузовики',
  bus: 'Автобусы', van: 'Фургоны', special: 'Спецтехника', water: 'Водная техника',
  tire: 'Шины', wheel: 'Диски', part: 'Запчасти', service: 'Услуги',
}
export const screen = find('#screen')
export const dialog = find('dialog')
export const esc = (value) =>
  String(value ?? '').replace(/[&<>"']/g, (letter) => `&#${letter.charCodeAt(0)};`)
export const money = (value) => `${Number(value).toLocaleString('ru')} ₽`
export const day = (value) => new Date(value).toLocaleDateString('ru')
export const icon = (name) =>
  `<svg class="icon" aria-hidden="true"><use href="/assets/icons.svg#${esc(name)}"/></svg>`
export const path = (url, data) =>
  url + '?' + new URLSearchParams(Object.entries(data).filter(([, value]) => value !== '' && value != null))
export const button = (title, attrs = '', style = 'ghost') =>
  `<button type="button" class="${style}" ${attrs}>${title}</button>`
export const submit = (title, style = 'button accent') => `<button class="${style}">${title}</button>`
export const input = (key, label, value = '', type = 'text', attrs = '') =>
  `<label>${esc(label)}<input name="${esc(key)}" type="${type}" value="${esc(value)}" ${attrs}></label>`
export const area = (key, label, value = '', attrs = '') =>
  `<label class="wide">${esc(label)}<textarea name="${esc(key)}" ${attrs}>${esc(value)}</textarea></label>`
export const check = (key, label, value = false) =>
  `<label class="check"><input type="checkbox" name="${esc(key)}" ${value ? 'checked' : ''}>${label}</label>`
export const select = (key, label, items, current = '', placeholder = 'Выберите', attrs = '') =>
  `<label>${esc(label)}<select aria-label="${esc(label || placeholder || key)}" name="${esc(key)}" ${attrs}>${placeholder ? `<option value="">${esc(placeholder)}</option>` : ''}${Object.entries(
    items,
  )
    .map(
      ([value, title]) =>
        `<option value="${esc(value)}" ${String(value) === String(current) ? 'selected' : ''}>${esc(title)}</option>`,
    )
    .join('')}</select></label>`
export const pairs = (items) => Object.fromEntries(items.map((item) => [item, item]))
export const values = (form) => Object.fromEntries(new FormData(form))
export const empty = (message = 'Пока ничего нет') => `<div class="empty">${esc(message)}</div>`
export const image = (item, size = 'small') =>
  item.media?.length
    ? `/photo/${esc(item.media[0])}/${size}`
    : item.demo_photo
      ? `/assets/cars/${item.demo_photo}.webp`
      : '/assets/blank.svg'
export const category = (slug) => state.categories.find((item) => item.slug === slug)
export const isProduct = (slug) => ['parts', 'tires'].includes(category(slug)?.root_slug)
export const categoryOptions = (items) => Object.fromEntries(items.map((item) => {
  const parents = item.titles?.slice(0, -1).join(' › ')
  return [item.slug, parents ? `${item.title} · ${parents}` : item.title]
}))
export const specs = (cat, source = {}, prefix = 'f_') =>
  Object.entries(cat?.fields || {})
    .map(([label, kind]) => {
      const key = prefix + label
      return Array.isArray(kind)
        ? select(key, label, pairs(kind), source[label] ?? source[key], 'Не выбрано')
        : input(key, label, source[label] ?? source[key], kind, 'step="any"')
    })
    .join('')
export function applyFieldRules(root, cat, prefix = 'f_') {
  const rules = cat?.field_rules
  if (!root || !rules || typeof rules !== 'object') return
  const inputs = name => {
    const selector = CSS.escape(prefix + name)
    const group = root.querySelector(`[data-field="${selector}"]`)
    return group ? all('input,select',group) : all(`[name="${selector}"]`,root)
  }
  const sources = new Map(Object.values(rules).map(rule => [rule.field,inputs(rule.field)]))
  function active(name,seen = new Set()) {
    if (!Object.hasOwn(rules,name)) return true
    if (seen.has(name)) return false
    seen.add(name)
    const rule = rules[name]
    const field = sources.get(rule.field).find(input => !['radio','checkbox'].includes(input.type) || input.checked)
    return active(rule.field,seen) && (!rule.in?.length || (field && rule.in.includes(field.value)))
  }
  const update = () => {
    for (const name of Object.keys(rules)) {
      const visible = !!active(name)
      for (const field of inputs(name)) {
        const wrapper = field.closest('.criterion') || field.closest('label') || field
        wrapper.hidden = !visible
        field.disabled = !visible
        if (visible) continue
        if (field.type === 'radio' || field.type === 'checkbox') field.checked = field.value === ''
        else field.value = ''
      }
    }
  }
  for (const fields of sources.values()) {
    for (const field of fields) field.addEventListener('input',update)
  }
  update()
}
export const roles = { dealer: 'Дилер', shop: 'Магазин', service: 'Автосервис', private: 'Частный продавец' }
export const status = {
  draft: 'Черновик',
  pending: 'На проверке',
  published: 'Опубликовано',
  rejected: 'Отклонено',
  archived: 'В архиве',
  sold: 'Продано',
  new: 'Новый',
  done: 'Исполнен',
  cancelled: 'Отменён',
  paid: 'Оплачено',
  failed: 'Отклонено',
  refunded: 'Возврат',
}
export const card = (item) =>
  `<article class="card${item.highlighted ? ' highlighted' : ''}"><a href="/offer/${item.id}" class="shot"><img loading="lazy" src="${image(item)}" alt="${esc(item.title)}">${item.promoted ? '<span class="paid">Продвижение</span>' : item.highlighted ? '<span class="paid highlight-tag">Выделено</span>' : ''}</a>${button(icon('heart'), `data-mark="favorite" data-id="${item.id}" aria-label="В избранное" aria-pressed="false"`, 'heart')}<a class="card-info" href="/offer/${item.id}"><strong>${money(item.price)}</strong><h3>${esc(item.title)} ${item.year || ''}</h3><div class="meta">${esc(item.attrs?.['Коробка'] || '')} ${item.km != null ? item.km.toLocaleString('ru') + ' км' : ''}</div><div class="city">${icon('pin')}${esc(item.city)}</div></a>${button(icon('compare'), `data-mark="compare" data-id="${item.id}" aria-label="Сравнить" aria-pressed="false"`, 'compare')}</article>`
let timer
let lastFocus = null
function setBackgroundInert(flag) {
  for (const node of all('body > header, body > section.hero, body > main, body > footer, body > nav.bottom')) {
    node.inert = flag
  }
}
function restoreFocus() {
  if (dialog.open) return
  setBackgroundInert(false)
  if (lastFocus && lastFocus.isConnected && typeof lastFocus.focus === 'function') {
    lastFocus.focus({ preventScroll: true })
  }
  lastFocus = null
}
dialog?.addEventListener('close', restoreFocus)
export function toast(message) {
  const node = find('#toast')
  node.textContent = message
  node.classList.add('on')
  clearTimeout(timer)
  timer = setTimeout(() => node.classList.remove('on'), 3400)
}
export function error(reason) {
  showError(find('dialog[open]') || find('main'), reason)
}
function showError(root, reason) {
  find('.error', root)?.remove()
  const node = document.createElement('div')
  node.className = 'error wide'
  node.setAttribute('role', 'alert')
  node.textContent = reason.message || 'Не удалось выполнить действие. Повторите попытку.'
  node.insertAdjacentHTML('beforeend',button(icon('close'), 'aria-label="Скрыть ошибку"','dismiss'))
  find('button', node).onclick = () => node.remove()
  if (root.matches('main')) root.prepend(node)
  else root.append(node)
  node.scrollIntoView({ block: 'nearest' })
}
export function modal(title, html) {
  if (!dialog.open) {
    lastFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
  }
  dialog.setAttribute('aria-label', title)
  dialog.innerHTML = `${button('×', 'aria-label="Закрыть"', 'close')}<h2>${esc(title)}</h2>${html}`
  find('.close', dialog).onclick = () => {
    dialog.close()
    restoreFocus()
  }
  dialog.scrollTop = 0
  if (!dialog.open) {
    setBackgroundInert(true)
    dialog.showModal()
  }
  requestAnimationFrame(() => {
    const target = find('input:not([type="hidden"]):not([hidden]), select:not([hidden]), textarea:not([hidden]), .mobile-menu-list a', dialog) || find('.close', dialog)
    target?.focus?.({ preventScroll: true })
  })
}
export async function api(action, data = {}) {
  const response = await fetch('/api/' + action, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Takt': '1' },
    body: JSON.stringify(data),
  })
  const output = await response
    .json()
    .catch(() => ({ error: 'Запрос не обработан. Проверьте размер и формат данных.' }))
  if (!response.ok || output.error) throw new Error(output.error || 'Ошибка запроса')
  return output
}
export function on(selector, event, callback, root = document) {
  for (const node of all(selector, root))
    node.addEventListener(event, async (event) => {
      try {
        await callback(node, event)
      } catch (reason) {
        error(reason)
      }
    })
}
export const click = (selector, callback, root) => on(selector, 'click', callback, root)
export function form(selector, callback, root = document) {
  on(
    selector,
    'submit',
    async (node, event) => {
      event.preventDefault()
      const sender = event.submitter
      const fields = values(node)
      find('.error', node)?.remove()
      if (sender) sender.disabled = true
      try {
        await callback(fields, node, sender)
      } catch (reason) {
        showError(find('dialog[open]') || (node.isConnected ? node : find('main')), reason)
      } finally {
        if (sender) sender.disabled = false
      }
    },
    root,
  )
}
export function login() {
  modal(
    'Вход и регистрация',
    `<div class="stack">
      <div class="row login-tabs" role="tablist">
        ${button('Телефон', 'data-auth-tab="phone" role="tab" aria-selected="true"', 'chip active')}
        ${button('Email', 'data-auth-tab="email" role="tab" aria-selected="false"', 'chip')}
        ${button('VK ID', 'data-oauth="vk"', 'chip')}
        ${button('Яндекс ID', 'data-oauth="yandex"', 'chip')}
      </div>
      <form class="stack" id="login">
        ${input('phone', 'Телефон', '+7', 'tel', 'required autocomplete="tel"')}
        ${state.demo ? `<small>Демо-аккаунты · выберите роль или введите другой номер</small><div class="row">${['Администратор', 'Модератор', 'Дилер', 'Магазин', 'Покупатель'].map((role, index) => button(role, `data-phone="7000000000${index + 1}"`, 'chip')).join('')}</div>` : ''}
        ${submit('Получить код')}
      </form>
      <form class="stack" id="login-email" hidden>
        ${input('email', 'Электронная почта', '', 'email', 'required autocomplete="email" placeholder="user@example.ru"')}
        ${submit('Получить код на email')}
      </form>
    </div>`,
  )
  click('[data-auth-tab]', (node) => {
    const mode = node.dataset.authTab
    all('[data-auth-tab]', dialog).forEach((b) => {
      const active = b === node
      b.classList.toggle('active', active)
      b.setAttribute('aria-selected', String(active))
    })
    find('#login', dialog).hidden = mode !== 'phone'
    find('#login-email', dialog).hidden = mode !== 'email'
  })
  click('[data-oauth]', async (node) => {
    const provider = node.dataset.oauth
    const res = await api('oauth_start', { provider })
    if (res.demo) {
      modal(
        provider === 'vk' ? 'Демо VK ID' : 'Демо Яндекс ID',
        `<form class="stack" id="oauth-demo">
          <div class="notice">Демо-режим: внешнее OAuth-подключение не вызывается.</div>
          ${input('external_id', 'ID аккаунта провайдера', `${provider}-demo-1`, 'text', 'required')}
          ${input('name', 'Отображаемое имя', provider === 'vk' ? 'Демо VK ID' : 'Демо Яндекс ID', 'text', 'required')}
          ${input('email', 'Email (опционально)', '', 'email')}
          ${check('consent', 'Принимаю <a href="/page/terms" target="_blank">соглашение</a> и даю <a href="/page/privacy" target="_blank">согласие на обработку данных</a>')}
          ${submit('Войти')}
        </form>`,
      )
      form('#oauth-demo', async (fields) => {
        await api('oauth_demo', { provider, ...fields })
        location.replace(page.mode === 'login' ? '/account' : location.href)
      })
    } else if (res.url) {
      location.assign(res.url)
    }
  })
  click('[data-phone]', (node) => (find('#login [name=phone]').value = '+' + node.dataset.phone))
  form('#login', async ({ phone }) => {
    const result = await api('code', { phone })
    modal(
      'Подтверждение',
      `<p>${esc(phone)}</p><form class="stack" id="verify">${result.demoCode ? `<div class="notice">Демо-код: <b>${esc(result.demoCode)}</b>. SMS не отправлено.</div>` : ''}${input('code', 'Код из SMS', result.demoCode || '', 'text', 'required autocomplete="one-time-code" inputmode="numeric"')}${input('name', 'Имя для нового аккаунта')}${check('consent', 'Принимаю <a href="/page/terms" target="_blank">соглашение</a> и даю <a href="/page/privacy" target="_blank">согласие на обработку данных</a>')}${submit('Войти')}</form>`,
    )
    form('#verify', async (data) => {
      await api('login', { phone, ...data })
      location.replace(page.mode === 'login' ? '/account' : location.href)
    })
  })
  form('#login-email', async ({ email }) => {
    const result = await api('email_code', { email })
    modal(
      'Подтверждение Email',
      `<p>${esc(email)}</p><form class="stack" id="verify-email">${result.demoCode ? `<div class="notice">Демо-код: <b>${esc(result.demoCode)}</b>. Письмо не отправлялось.</div>` : ''}${input('code', 'Код из письма', result.demoCode || '', 'text', 'required autocomplete="one-time-code" inputmode="numeric"')}${input('name', 'Имя для нового аккаунта')}${check('consent', 'Принимаю <a href="/page/terms" target="_blank">соглашение</a> и даю <a href="/page/privacy" target="_blank">согласие на обработку данных</a>')}${submit('Войти')}</form>`,
    )
    form('#verify-email', async (data) => {
      await api('email_login', { email, ...data })
      location.replace(page.mode === 'login' ? '/account' : location.href)
    })
  })
}
export function requireLogin() {
  if (state.user) return true
  login()
  return false
}
export function marks() {
  for (const node of all('[data-mark]')) {
    const { mark: kind, id } = node.dataset
    const selected = !!state.saved?.some((item) => item.kind === kind && item.listing === +id)
    node.classList.toggle('selected', selected)
    node.setAttribute('aria-pressed', String(selected))
    node.onclick = async () => {
      if (!requireLogin()) return
      try {
        const remove = node.classList.contains('selected')
        await api('mark', { kind, id, remove })
        state.saved = state.saved.filter(item => item.kind !== kind || item.listing !== +id)
        if (!remove) state.saved.push({kind,listing:+id})
        node.classList.toggle('selected', !remove)
        node.setAttribute('aria-pressed', String(!remove))
        if (remove && ['favorites', 'compare'].includes(page.mode)) location.reload()
        else toast(remove ? 'Удалено из списка' : 'Добавлено в список')
      } catch (reason) {
        error(reason)
      }
    }
  }
}
