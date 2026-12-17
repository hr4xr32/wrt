/** Private buyer/seller workspaces and the separate platform-services checkout. */
import {
  find,
  screen,
  params,
  state,
  dialog,
  day,
  esc,
  button,
  submit,
  input,
  area,
  money,
  empty,
  status,
  modal,
  toast,
  api,
  click,
  form,
} from './ui.js'
import { upload } from './photos.js'

function listenForMessages(refresh) {
  const url = `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/events`
  let socket, retry, stable
  let delay = 1000
  function connect() {
    if (socket || document.hidden) return
    clearTimeout(retry)
    socket = new WebSocket(url)
    socket.onopen = () => {
      stable = setTimeout(() => (delay = 1000), 15000)
      refresh()
    }
    socket.onmessage = refresh
    socket.onclose = () => {
      clearTimeout(stable)
      socket = undefined
      retry = setTimeout(connect, delay)
      delay = Math.min(delay * 2, 30000)
    }
  }
  window.addEventListener('pagehide', () => {
    clearTimeout(retry)
    clearTimeout(stable)
    if (socket) {
      socket.onclose = null
      socket.close()
      socket = undefined
    }
  })
  window.addEventListener('pageshow', connect)
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) return
    if (socket?.readyState === WebSocket.OPEN) refresh()
    else connect()
  })
  connect()
}

export async function messages() {
  const id = +params.get('dialog')
  let revision = 0
  screen.innerHTML = `<h1>Сообщения</h1><div class="layout"><div class="panel" id="list"></div><div class="panel stack">${id ? `<div class="row"><a id="listing"></a><div class="spacer"></div>${button('Блокировать', 'id="block"', 'chip')}${button('Разблокировать', 'id="unblock"', 'chip')}</div><div class="thread" aria-live="polite"></div><form id="send" class="stack">${area('body', 'Сообщение')}<div class="row"><label class="grow">Фото<input type="file" accept="image/*" name="photo"></label>${submit('Отправить')}</div></form>` : empty('Выберите диалог или напишите продавцу из объявления')}</div></div>`
  if (id) find('#listing').insertAdjacentHTML('beforebegin','<a href="/messages" class="mobile back-chat">← Все диалоги</a>')
  async function refresh() {
    const requested = ++revision
    const rows = id ? await api('read', { dialog: id }) : []
    const items = await api('dialogs')
    if (requested !== revision) return
    find('#list').innerHTML =
      items
        .map(
          (item) =>
            `<div class="item"><a href="/messages?dialog=${item.id}"><strong>${esc(item.title)}</strong>${item.unread ? ` <span class="tag">${item.unread}</span>` : ''}<p class="muted">${esc(item.last?.slice(0, 70))}</p></a></div>`,
        )
        .join('') || empty('Нет диалогов')
    if (!id) return
    const current = items.find((item) => item.id === id)
    const listing = find('#listing')
    listing.hidden = !current
    if (current) {
      listing.href = '/offer/' + current.listing
      listing.textContent = current.title
    }
    const thread = find('.thread')
    thread.innerHTML = rows
      .reverse()
      .map(
        (item) =>
          `<div class="bubble ${item.mine ? 'mine' : ''}"><small>${esc(item.name)} · ${new Date(item.sent).toLocaleString('ru')}</small>${item.photo ? `<img src="/photo/${item.photo}/large" alt="Фото">` : ''}<p class="prose">${esc(item.body)}</p>${item.mine ? `<small>${item.seen ? 'Прочитано' : 'Отправлено'}</small>` : button('Пожаловаться', `data-report="${item.id}"`, 'muted')}</div>`,
      )
      .join('')
    thread.scrollTop = thread.scrollHeight
    click('[data-report]', (node) => {
      modal(
        'Жалоба на сообщение',
        `<form class="stack" id="report">${area('body', 'Причина')}${submit('Отправить')}</form>`,
      )
      form('#report', async (data) => {
        await api('report', { ...data, message: node.dataset.report })
        dialog.close()
        toast('Передано модератору')
      })
    })
  }
  await refresh()
  form('#send', async (data, node) => {
    const photo = data.photo.size ? (await upload(data.photo)).id : null
    await api('send', { body: data.body, photo, dialog: id })
    node.reset()
    await refresh()
  })
  click('#block,#unblock', async (node) => {
    await api('block', { dialog: id, remove: node.id === 'unblock' })
    toast('Настройки диалога изменены')
  })
  listenForMessages(refresh)
}
export async function orders() {
  const items = await api('orders')
  const deliveryLabels = { pickup: 'Самовывоз', cdek: 'СДЭК', russian_post: 'Почта России', boxberry: 'Boxberry' }
  screen.innerHTML = `<h1>Заказы</h1><div class="notice">Резервирование, доставка (СДЭК / Почта России / Boxberry) и трек-номера.</div><section class="panel">${items
    .map(
      (item) =>
        `<div class="item row"><div class="grow"><strong>${esc(item.title)}</strong><p>${item.mine ? 'Покупка' : 'Продажа · ' + esc(item.name)} · ${item.quantity} шт. · ${money(item.price * item.quantity)} · ${day(item.at)}</p><p class="muted">Доставка: ${esc(deliveryLabels[item.delivery_provider] || 'Самовывоз')}${item.delivery_cost ? ` (${money(item.delivery_cost)})` : ''}${item.pvz_address ? ` · ПВЗ: ${esc(item.pvz_address)}` : ''}${item.tracking_number ? ` · Трек: <b>${esc(item.tracking_number)}</b>` : ''}${item.commission_amount ? ` · Комиссия площадки: ${money(item.commission_amount)}` : ''}</p></div><span class="tag">${status[item.status]}</span>${!item.mine && item.status !== 'cancelled' ? button('Трек-номер', `data-track="${item.id}"`, 'chip') : ''}${item.status === 'new' ? `${!item.mine ? button('Исполнен', `data-order="${item.id}"`) : ''}${button('Отменить', `data-order="${item.id}" data-cancel`)}` : ''}</div>`,
    )
    .join('') || empty()}</section>`
  click('[data-order]', async (node) => {
    await api('fulfill', { id: node.dataset.order, cancel: node.hasAttribute('data-cancel') })
    location.reload()
  })
  click('[data-track]', (node) => {
    modal(
      'Указать трек-номер',
      `<form id="track-form" class="stack">${input('tracking_number', 'Трек-номер отправления', '', 'text', 'required maxlength="64"')}${submit('Сохранить трек')}</form>`,
    )
    form('#track-form', async (data) => {
      await api('fulfill', { id: node.dataset.track, update_tracking: true, tracking_number: data.tracking_number })
      location.reload()
    })
  })
}
function requestId() {
  if (crypto.randomUUID) return crypto.randomUUID()
  const hex = [...crypto.getRandomValues(new Uint8Array(16))]
    .map((byte) => byte.toString(16).padStart(2, '0'))
    .join('')
  return [
    hex.slice(0, 8),
    hex.slice(8, 12),
    '4' + hex.slice(13, 16),
    'a' + hex.slice(17, 20),
    hex.slice(20),
  ].join('-')
}
function priceDetails(item) {
  return item.promo
    ? `<span>Цена ${money(item.base_amount)} · Промокод ${esc(item.promo)}: −${money(item.discount)} · Итого </span>`
    : ''
}
async function checkout(order) {
  const result = await api('buy', order)
  if (result.state === 'pending' && result.url) location.assign(result.url)
  else location.assign(`/billing?invoice=${result.id}`)
}
export async function billing() {
  const company = +params.get('company'),
    listing = +params.get('listing'),
    invoice = params.get('invoice')
  const firm = state.firms.find((item) => item.id === company)
  const { items, credits, firms: ownedFirms = [], receivables = [] } = await api('payments')
  const firmBilling = ownedFirms.find((item) => item.id === company)
  const providerNames = { demo: 'Демо', yookassa: 'ЮKassa', tbank: 'Т-Банк', cloudpayments: 'CloudPayments' }
  const services = state.services.filter((item) => ['renew', 'boost', 'highlight'].includes(item.code) === !!listing)
  const plans = state.plans.filter(
    (plan) => ['shop', 'wholesale'].includes(plan.code) === (firm?.kind === 'shop'),
  )
  screen.innerHTML = `<h1>Тарифы и платежи</h1>${state.demo ? '<div class="notice warning">ДЕМО-КАССА · Деньги не списываются. Только тестовые операции.</div>' : ''}<div class="toolbar"><a href="/billing" class="chip">Личный счёт</a>${state.firms
    .filter((item) => item.access === 'owner')
    .map(
      (item) =>
        `<a class="chip ${company === item.id ? 'active' : ''}" href="/billing?company=${item.id}">${esc(item.name)}</a>`,
    )
    .join('')}</div>
 <div class="panel stack">${input('promo', 'Промокод · если есть', '', 'text', 'maxlength="32" autocomplete="off" placeholder="Введите код"')}<small>Выберите услугу или тариф ниже. Перед выставлением счёта со скидкой вы увидите итоговую цену.</small></div>
 ${company && firm ? `<h2>${esc(firm.name)}</h2><div class="columns">${plans.map((plan) => `<div class="panel stack"><h3>${esc(plan.title)}</h3><strong class="metric">${money(plan.monthly)} / мес.</strong><span>${plan.capacity} объявлений · ${plan.seats} сотрудников · ${plan.branches} филиалов</span><small>${plan.feed ? 'Импорт CSV, XML, JSON' : 'Ручное размещение'} · ${plan.analytics ? 'Статистика' : 'Базовый кабинет'}</small>${button('На месяц', `data-buy="${plan.code}"`, 'button accent')}${button('На год · ' + money(plan.monthly * 10), `data-buy="${plan.code}" data-annual`)}</div>`).join('')}</div>` : `<div class="panel"><h3>${listing ? 'Услуги для объявления № ' + listing : 'Пакеты и размещения'}</h3><p>Осталось поднятий: ${credits?.pack || 0} · Дополнительных публикаций: ${credits?.extra || 0}</p>${listing && credits?.pack ? button('Поднять из пакета', 'id="credit"') : ''}${services.map((item) => `<div class="item row"><strong class="grow">${esc(item.title)}</strong>${button(money(item.price), `data-buy="${item.code}"`, 'button accent')}</div>`).join('')}<p class="muted">Размещение сверх лимита списывает одну оплаченную публикацию при отправке на проверку. Для продвижения откройте опубликованное объявление в кабинете.</p><a class="chip" href="/account">Мои объявления</a></div>`}
 ${receivables.length ? `<div class="panel"><h2>Задолженности и закрывающие акты</h2>${receivables.map((r) => `<div class="item row"><span class="grow"><b>${esc(r.company_name)}</b> · оплачено ${money(r.paid_amount)} из ${money(r.amount)} · срок до ${day(r.due_at)} ${esc(r.note)}</span><span class="tag">${esc(r.status)}</span></div>`).join('')}</div>` : ''}
 <div class="panel"><h2>История операций</h2>${items.map((item) => `<div class="item row"><span class="grow">${day(item.at)} · ${esc(item.product)} · ${priceDetails(item)}${money(item.amount)} · ${providerNames[item.provider] || esc(item.provider)}</span><a class="chip" href="/invoice/${esc(item.id)}/pdf" target="_blank" rel="noopener">PDF</a><a class="chip" href="/invoice/${esc(item.id)}/doc" target="_blank" rel="noopener">Акт</a>${button(item.state === 'paid' && item.issue ? 'Оплачено · нужна активация' : item.state === 'pending' ? 'Ожидает оплаты' : status[item.state], `data-invoice="${item.id}"`, 'chip')}</div>`).join('') || empty('Счетов ещё нет')}</div>`
  if (firm) {
    find('.columns').insertAdjacentHTML(
      'beforebegin',
      `<p class="muted">При смене тарифа остаток оплаты пересчитывается в срок по цене нового счёта. Бесплатные дни не переносятся. Продление того же тарифа добавляет срок к действующему.</p>
      <div class="panel row"><label class="grow"><input type="checkbox" id="auto-renew" ${firmBilling?.auto_renew ? 'checked' : ''}> Согласие на автопродление подписки (при наличии привязанного метода у провайдера)</label></div>`,
    )
    find('#auto-renew')?.addEventListener('change', async (ev) => {
      await api('auto_renew', { company, enabled: ev.target.checked })
      toast(ev.target.checked ? 'Согласие на автопродление сохранено' : 'Автопродление отключено')
    })
  }
  click('#credit', async () => {
    await api('use_credit', { listing })
    location.assign('/account')
  })
  const requests = new Map()
  click('[data-buy]', async (node) => {
    node.disabled = true
    const promo = find('[name=promo]').value.trim()
    const product = node.dataset.buy
    const annual = node.hasAttribute('data-annual')
    const key = JSON.stringify([product, annual, promo.toUpperCase()])
    if (!requests.has(key)) requests.set(key, requestId())
    const order = { product, company: company || null, listing: listing || null, annual, promo, request: requests.get(key) }
    try {
      if (!promo) return await checkout(order)
      const quote = await api('buy', { ...order, preview: true })
      if (!quote.preview) return location.assign(`/billing?invoice=${quote.id}`)
      const item = (firm ? plans : services).find((item) => item.code === product)
      modal('Проверьте сумму', `<form id="confirm-price" class="stack">
        <strong>${esc(item.title)}${firm ? (annual ? ' · На год' : ' · На месяц') : ''}</strong>
        ${priceDetails(quote)}<strong class="metric">${money(quote.amount)}</strong>
        <small>Счёт резервирует одно применение промокода. Неоплаченный счёт можно открыть в истории.</small>
        ${submit('Выставить счёт')}
      </form>`)
      form('#confirm-price', () => checkout({ ...order, expected_amount: quote.amount }))
    } finally {
      node.disabled = false
    }
  })
  function show(id) {
    const payment = items.find((item) => item.id === id)
    if (!payment) return
    const demo = payment.provider === 'demo',
      pending = payment.state === 'pending'
    modal(
      demo ? 'Демо-счёт' : 'Счёт за услуги',
      `<div class="stack"><small>№ ${payment.id}</small>${priceDetails(payment)}<strong class="metric">${money(payment.amount)}</strong><p>${esc(payment.product)} · ${pending ? 'Ожидает оплаты' : status[payment.state]}</p>${pending ? (demo ? `${button('Симулировать оплату', 'id="success"', 'button accent')}${button('Симулировать отказ', 'id="fail"')}` : payment.url ? `${button('Проверить статус', 'id="success"', 'button accent')}<a href="${esc(payment.url)}">Перейти к оплате</a>` : button('Повторить запрос к провайдеру', 'id="resume"', 'button accent')) : ''}<div class="row"><a class="chip" href="/invoice/${esc(payment.id)}/pdf" target="_blank" rel="noopener">Скачать PDF-счёт / акт</a><a class="chip" href="/invoice/${esc(payment.id)}/doc" target="_blank" rel="noopener">Печатная форма (RU)</a></div>${button('Печать сведений', 'id="print"')}</div>`,
    )
    click('#resume', () => checkout({
      request: id, product: payment.product, company: payment.company, listing: payment.listing,
      annual: payment.months === 12, promo: payment.promo,
    }))
    if (payment.state === 'paid' && payment.issue) {
      find('#print').insertAdjacentHTML('beforebegin', `<div class="notice warning">${esc(payment.issue)}</div>${button('Активировать без повторной оплаты', 'id="reapply"', 'button accent')}`)
      click('#reapply', async () => {
        const result = await api('settle', { id, retry: true })
        if (result.issue && result.state === 'paid') throw new Error(result.issue)
        location.replace('/billing')
      })
    }
    click('#success,#fail', async (node) => {
      const result = await api('settle', { id, success: node.id === 'success' })
      if (result.state === 'pending') throw new Error('Ожидаем ответ провайдера')
      if (result.issue) {
        Object.assign(payment, result)
        return show(id)
      }
      location.replace('/billing')
    })
    click('#print', () => window.print())
  }
  click('[data-invoice]', (node) => show(node.dataset.invoice))
  if (invoice) show(invoice)
}
