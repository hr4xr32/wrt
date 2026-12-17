/** Public discovery, item galleries, vendor pages, maps and buyer actions. */
import { versions } from './versions.js'
import {
  find,
  all,
  page,
  params,
  state,
  screen,
  dialog,
  esc,
  money,
  icon,
  path,
  button,
  submit,
  input,
  area,
  select,
  empty,
  category,
  specs,
  applyFieldRules,
  roles,
  card,
  modal,
  toast,
  api,
  on,
  click,
  form,
  requireLogin,
  values,
  marks,
  image,
} from './ui.js'

export function city() {
  modal(
    'Регион поиска',
    `<form id="choosecity" class="stack">${input('city', 'Город', page.filters.city || '')}<div class="row">${['Москва', 'Санкт-Петербург', 'Казань', 'Краснодар', 'Пермь', 'Сочи', 'Омск', 'Вся Россия'].map((name) => button(name, 'data-region', 'chip')).join('')}</div>${submit('Применить')}</form>`,
  )
  click(
    '[data-region]',
    (node) => (find('[name=city]', dialog).value = node.textContent === 'Вся Россия' ? '' : node.textContent),
  )
  form('#choosecity', (data) => location.assign(path('/search', { ...page.filters, ...data, offset: '' })))
}
function carousel() {
  const slides = [
    [23, 5, 'Audi R8 V10 plus'],
    [7, 3, 'Chevrolet Camaro'],
    [11, 2, 'Mercedes-Benz AMG GT'],
  ]
  let index = 0
  click('[data-slide]', (node) => {
    index = (index + Number(node.dataset.slide) + slides.length) % slides.length
    const [photo, id, title] = slides[index]
    find('.panorama').style.backgroundImage = `url(/assets/cars/${photo}.webp)`
    find('#feature').href = `/offer/${id}`
    find('#feature span').textContent = title
    all('#progress i').forEach((dot, position) => dot.classList.toggle('current', position === index))
  })
}
export function suggest(root) {
  const make = find('[name=make]', root),
    model = find('[name=model]', root)
  if (!make || !model) return
  make.setAttribute('list', 'makes')
  model.setAttribute('list', 'models')
  root.insertAdjacentHTML('beforeend', '<datalist id="makes"></datalist><datalist id="models"></datalist>')
  let wait
  let generation = 0
  async function lookup() {
    const request = ++generation
    const rows = await api('models', { q: make.value + ' ' + model.value })
    if (request !== generation || !root.isConnected) return
    find('#makes', root).innerHTML = [...new Set(rows.map((row) => row.make))]
      .map((value) => `<option value="${esc(value)}"></option>`)
      .join('')
    find('#models', root).innerHTML = rows
      .map((row) => `<option value="${esc(row.model)}">${esc(row.make)}</option>`)
      .join('')
  }
  on(
    '[name=make],[name=model]',
    'input',
    () => {
      generation++
      clearTimeout(wait)
      wait = setTimeout(lookup, 220)
    },
    root,
  )
  on('[name=make],[name=model]', 'focus', lookup, root)
}
export function market() {
  if (page.mode === 'home' && state.demo) carousel()
  const filters = page.filters,
    cat = category(filters.category),
    transport = cat?.vehicle
  find('#city').textContent = filters.city || 'Вся Россия'
  all('[data-cat]').forEach((node) => node.classList.toggle('active', node.dataset.cat === filters.category))
  const field = (key, title, type = 'text') =>
    `<input type="${type}" min="0" name="${key}" aria-label="${title}" placeholder="${title}" value="${esc(filters[key])}">`
  const more = Object.keys(filters).some(
    (key) => !['category', 'make', 'model', 'max', 'from', 'sort', 'offset'].includes(key),
  )
  find('#filters').innerHTML =
    `<form id="finder"><input type="hidden" name="category" value="${esc(filters.category)}"><div class="bar">${field('make', transport ? 'Марка' : 'Бренд')}${field('model', 'Модель')}${field('max', 'Цена до, ₽', 'number')}${transport ? field('from', 'Год от', 'number') : field('q', 'Поиск')}${button(icon('sliders') + 'Все фильтры', 'id="expand"')}${submit(icon('search') + 'Найти')}</div>
 <div class="extra" ${more ? '' : 'hidden'}><div class="columns">${transport ? input('q', 'Название, индекс, описание', filters.q) : ''}${input('city', 'Город', filters.city)}${input('min', 'Цена от, ₽', filters.min, 'number')}${transport ? input('to', 'Год до', filters.to, 'number') + input('km', 'Пробег до, км', filters.km, 'number') : ''}${select('seller_type', 'Продавец', roles, filters.seller_type, 'Все')}${specs(cat, filters)}</div><hr><div class="row"><a class="ghost" href="/category/${esc(cat?.slug || 'cars')}">Сбросить</a>${button(icon('heart') + 'Сохранить поиск', 'id="save-search"')}${submit('Применить')}</div></div></form>`
  suggest(find('#finder'))
  applyFieldRules(find('#finder'), cat, 'f_')
  if (cat?.parent_slug) {
    const parentCat = category(cat.parent_slug)
    if (parentCat) {
      find('#finder').insertAdjacentHTML(
        'afterbegin',
        `<div class="row subcats"><a class="chip" href="/category/${esc(parentCat.slug)}">← ${esc(parentCat.title)}</a><span class="tag">${esc(cat.title)}</span></div>`,
      )
    }
  }
  const subcats = (state.categories || []).filter((c) => c.parent_slug === filters.category && c.enabled)
  if (subcats.length) {
    find('#finder').insertAdjacentHTML(
      'afterbegin',
      `<div class="row subcats">${subcats.map((c) => `<a class="chip" href="/category/${esc(c.slug)}">${esc(c.title)}</a>`).join('')}</div>`,
    )
  }
  if (filters.category === 'tires') {
    find('#finder').insertAdjacentHTML(
      'afterend',
      `<div class="row" style="margin-top:8px">${button('Шинно-дисковый калькулятор (PCD / ET / DIA)', 'id="tire-calc-btn"', 'chip')}</div>`,
    )
    click('#tire-calc-btn', () => {
      modal(
        'Шинно-дисковый калькулятор',
        `<form id="tire-calc" class="stack">
          <div class="calc-grid">
            <div class="stack"><b>Штатный размер</b>
              ${input('w1', 'Ширина, мм', 205, 'number', 'min="125" max="355"')}
              ${input('p1', 'Профиль, %', 55, 'number', 'min="25" max="85"')}
              ${input('r1', 'Диаметр R, дюймы', 16, 'number', 'min="12" max="24"')}
              ${input('et1', 'Вылет ET, мм', 45, 'number')}
              ${input('pcd1', 'PCD (разболтовка)', '5x114.3', 'text')}
              ${input('dia1', 'DIA (ЦО), мм', 67.1, 'number', 'step="0.1"')}
            </div>
            <div class="stack"><b>Новый размер</b>
              ${input('w2', 'Ширина, мм', 225, 'number', 'min="125" max="355"')}
              ${input('p2', 'Профиль, %', 45, 'number', 'min="25" max="85"')}
              ${input('r2', 'Диаметр R, дюймы', 17, 'number', 'min="12" max="24"')}
              ${input('et2', 'Вылет ET, мм', 40, 'number')}
              ${input('pcd2', 'PCD (разболтовка)', '5x114.3', 'text')}
              ${input('dia2', 'DIA (ЦО), мм', 67.1, 'number', 'step="0.1"')}
            </div>
          </div>
          <div id="calc-out" class="calc-result panel"></div>
        </form>`,
      )
      const calc = () => {
        const f = values(find('#tire-calc', dialog))
        const d1 = +f.r1 * 25.4 + 2 * (+f.w1 * (+f.p1 / 100))
        const d2 = +f.r2 * 25.4 + 2 * (+f.w2 * (+f.p2 / 100))
        const diff = d2 - d1
        const clearance = diff / 2
        const speed100 = (100 * d2) / Math.max(1, d1)
        const etDiff = +f.et2 - +f.et1
        const pcdMatch = (f.pcd1 || '').trim().toLowerCase() === (f.pcd2 || '').trim().toLowerCase()
        const diaOk = +f.dia2 >= +f.dia1
        find('#calc-out', dialog).innerHTML = `
          <p>Внешний диаметр: <b>${d1.toFixed(1)} мм</b> → <b>${d2.toFixed(1)} мм</b> (${diff >= 0 ? '+' : ''}${diff.toFixed(1)} мм)</p>
          <p>Изменение клиренса: <b>${clearance >= 0 ? '+' : ''}${clearance.toFixed(1)} мм</b> · Реальная скорость при 100 км/ч: <b>${speed100.toFixed(1)} км/ч</b></p>
          <p>Вылет ET: <b>${etDiff >= 0 ? '+' : ''}${etDiff} мм</b> · PCD: <b>${pcdMatch ? 'совпадает' : 'не совпадает!'}</b> · DIA: <b>${diaOk ? (+f.dia2 > +f.dia1 ? 'потребуются центровочные кольца' : 'точное совпадение') : 'не встанет (ЦО меньше штатного)!'}</b></p>`
      }
      on('input', 'input', calc, find('#tire-calc', dialog))
      calc()
    })
  }
  if (filters.fits || (state.garage?.length && ['parts', 'tires'].includes(filters.category))) {
    const garage = Object.fromEntries((state.garage || []).map((model) => [model.id, `${model.make} ${model.model}`]))
    if (filters.fits && !Object.hasOwn(garage, filters.fits)) garage[filters.fits] = `Модель № ${filters.fits}`
    find('#finder').insertAdjacentHTML('afterbegin', `<div class="row">${select('fits', 'Совместимость', garage, filters.fits, 'Все модели')}<a href="/catalog" class="chip">Выбрать из каталога</a></div>`)
    on('#finder [name=fits]', 'change', () => find('#finder').requestSubmit())
  }
  if (['parts', 'tires'].includes(filters.category))
    find('.extra .columns').insertAdjacentHTML(
      'afterbegin',
      '<a class="ghost" href="/catalog">Подобрать по автомобилю</a>',
    )
  find('#sort').innerHTML =
    `<label>${icon('sort')}${select('sort', '', { date: 'По дате', low: 'Сначала дешевле', high: 'Сначала дороже', popular: 'По популярности', km: 'По пробегу', smart: 'По актуальности' }, filters.sort || 'smart', '')}</label><a class="ghost" href="${esc(path('/map', filters))}">${icon('pin')}На карте</a>`
  const query = () => ({ ...values(find('#finder')), sort: find('[name=sort]').value })
  click('#expand', () => (find('.extra').hidden = !find('.extra').hidden))
  form('#finder', () => {
    const url = path('/search', query())
    const history = JSON.parse(localStorage.getItem('queries') || '[]')
    localStorage.setItem(
      'queries',
      JSON.stringify([url, ...history.filter((item) => item !== url)].slice(0, 10)),
    )
    location.assign(url)
  })
  on('[name=sort]', 'change', () => location.assign(path('/search', query())))
  click('#save-search', async () => {
    if (!requireLogin()) return
    await api('subscribe', { filters: query() })
    toast('Поиск сохранён в кабинете')
  })
  find('#ads').innerHTML = state.ads
    .map(
      (ad) =>
        `<a class="banner" href="/ad/${ad.id}" target="_blank" rel="sponsored nofollow noopener"><strong>${esc(ad.title)}</strong><small>Реклама · ${esc(ad.sponsor)} · erid: ${esc(ad.erid)}</small></a>`,
    )
    .join('')
  const offset = Number(filters.offset || 0)
  find('#pagination').innerHTML = [-24, 24]
    .map((delta) =>
      offset + delta >= 0 && (offset + delta < page.results.count || delta < 0)
        ? `<a class="button" href="${esc(path('/search', { ...filters, offset: offset + delta }))}">${delta > 0 ? 'Дальше' : 'Назад'}</a>`
        : '',
    )
    .join('')
}
export function catalog() {
  screen.innerHTML = `<h1>Каталог моделей</h1><div class="panel"><form id="models-form" class="formgrid">${input('q', 'Марка, модель или индекс', params.get('q'))}${select('kind', 'Транспорт', { car: 'Автомобили', motorcycle: 'Мотоциклы', moped: 'Мопеды и скутеры', truck: 'Грузовики', bus: 'Автобусы', van: 'Фургоны', special: 'Спецтехника', water: 'Водная техника', tire: 'Шины', wheel: 'Диски', part: 'Запчасти', service: 'Услуги' }, params.get('kind'), 'Все виды')}<div class="row wide">${submit('Поиск')}${button('Предложить модель', 'id="propose"')}<span class="muted">${state.model_count.toLocaleString('ru')} записей</span></div></form></div><div id="catalog" class="panel"></div>`
  let generation = 0
  async function load(fields, offset = 0) {
    const request = ++generation
    const rows = await api('models', { ...fields, offset })
    if (request !== generation) return
    find('#catalog').innerHTML =
      rows
        .map(
          (item, index) =>
            `<div class="item row"><div class="grow"><strong>${esc(item.make)} ${esc(item.model)}</strong><p class="muted">${esc([item.kind, item.aliases, item.specs.generation, item.specs.from].filter(Boolean).join(' · '))}</p></div>${button('Данные', `data-model="${index}"`, 'chip')}<a class="ghost" href="${esc(path('/search', { make: item.make, model: item.model }))}">Предложения</a></div>`,
        )
        .join('') || empty('Совпадений нет')
    find('#catalog').insertAdjacentHTML(
      'beforeend',
      `<div class="row">${offset ? button('Назад', 'id="prev"') : ''}${rows.length === 80 ? button('Дальше', 'id="next"') : ''}</div>`,
    )
    click('[data-model]', (node) => versions(rows[node.dataset.model]))
    all('[data-model]').forEach((node) => {
      const model = rows[node.dataset.model]
      if (model.versions) node.textContent = `Версии · ${model.versions}`
      node.insertAdjacentHTML(
        'afterend',
        `<a class="chip" href="/category/parts?fits=${model.id}">Запчасти</a><a class="chip" href="/category/tires?fits=${model.id}">Колёса</a>${state.garage?.some((entry) => entry.id === model.id) ? '<a class="chip" href="/account?tab=garage">В гараже</a>' : button('+ В гараж', `data-garage="${model.id}"`, 'chip')}`,
      )
    })
    click('[data-garage]', async (node) => {
      if (!requireLogin()) return
      state.garage = await api('garage', { model: node.dataset.garage })
      node.outerHTML = '<a class="chip" href="/account?tab=garage">В гараже</a>'
      toast('Модель добавлена в гараж')
    })
    click('#prev,#next', (node) => {
      scrollTo(0, 0)
      const current = values(find('#models-form'))
      if (current.q !== fields.q || current.kind !== fields.kind) return load(current)
      return load(fields, offset + (node.id === 'next' ? 80 : -80))
    })
  }
  form('#models-form', (fields) => load(fields))
  click('#propose', propose)
  return load(values(find('#models-form')))
}
export function propose() {
  if (!requireLogin()) return
  modal(
    'Предложить модель',
    `<form class="stack" id="suggest">${select('kind', 'Тип', { car: 'Автомобили', motorcycle: 'Мотоциклы', moped: 'Мопеды и скутеры', truck: 'Грузовики', bus: 'Автобусы', van: 'Фургоны', special: 'Спецтехника', water: 'Водная техника', tire: 'Шины', wheel: 'Диски', part: 'Запчасти', service: 'Услуги' }, 'car', '')}${input('make', 'Марка')}${input('model', 'Модель')}${input('aliases', 'Другие написания и индексы')}${submit('На проверку')}</form>`,
  )
  form('#suggest', async (data) => {
    await api('propose', data)
    dialog.close()
    toast('Заявка отправлена')
  })
}
export function offer() {
  const item = page.entry,
    id = item.id
  find('#actions').innerHTML =
    `<div class="stack">${button(icon('chat') + 'Написать продавцу', 'id="message"', 'button accent')}${button('Показать телефон', 'id="contact"', 'button')}${['parts', 'tires'].includes(item.category) ? button(`Заказать · в наличии ${item.stock}`, 'id="reserve"') : ''}<div class="row">${button(icon('heart') + 'Избранное', `data-mark="favorite" data-id="${id}"`, 'chip')}${button(icon('compare') + 'Сравнить', `data-mark="compare" data-id="${id}"`, 'chip')}</div><small>Проверяйте товар при встрече. Не сообщайте коды из SMS.</small>${button('Пожаловаться', 'id="report"', 'muted')}</div>`
  if (['parts', 'tires'].includes(item.category)) {
    api('compatibility', { listing: id })
      .then((rows) => {
        if (!rows?.length) return
        const axleNames = { front: 'Передняя ось', rear: 'Задняя ось', all: 'Все оси' }
        find('#actions').insertAdjacentHTML(
          'afterend',
          `<div class="panel stack"><h3>Применяемость (${rows.length})</h3>${rows
            .map((r) => {
              const bits = [
                r.year_from || r.year_to ? `${r.year_from || ''}–${r.year_to || ''}` : '',
                r.engine || '',
                axleNames[r.axle] || '',
              ].filter(Boolean)
              return `<div class="item row"><b class="grow">${esc(r.make)} ${esc(r.model)}</b><span class="muted">${esc(bits.join(' · ') || 'Все модификации')}</span></div>`
            })
            .join('')}</div>`,
        )
      })
      .catch(() => {})
  }
  if (item.media.length > 1) {
    find('.thumbnails').innerHTML = item.media
      .map((photo) => `<button data-photo="${photo}"><img src="/photo/${photo}/small" alt="Фото"></button>`)
      .join('')
    click('[data-photo]', (node) => (find('.gallery img').src = `/photo/${node.dataset.photo}/large`))
  }
  click('#contact', async (node) => {
    if (requireLogin()) node.textContent = '+' + (await api('contact', { id })).phone
  })
  click('#message,#report,#reserve', (node) => {
    if (!requireLogin()) return
    const action = { message: 'send', report: 'report', reserve: 'order' }[node.id]
    const deliveryBlock =
      action === 'order'
        ? input('quantity', 'Количество', 1, 'number', `min="1" max="${item.stock}"`) +
          select(
            'delivery_provider',
            'Способ получения',
            { pickup: 'Самовывоз (0 ₽)', cdek: 'СДЭК (350 ₽)', russian_post: 'Почта России (290 ₽)', boxberry: 'Boxberry (320 ₽)' },
            'pickup',
            '',
          ) +
          '<div id="pvz-box" class="stack" hidden></div><input type="hidden" name="pvz_code"><input type="hidden" name="pvz_address">' +
          '<p class="muted">Резерв товара и расчёт доставки. Трек-номер появится в разделе «Заказы».</p>'
        : area('body', action === 'send' ? 'Сообщение' : 'Причина', '', 'required')
    modal(node.textContent, `<form class="stack" id="act">${deliveryBlock}${submit('Отправить')}</form>`)
    if (action === 'order') {
      const loadPvz = async () => {
        const prov = find('[name=delivery_provider]', dialog).value
        const box = find('#pvz-box', dialog)
        if (prov === 'pickup') {
          box.hidden = true
          find('[name=pvz_code]', dialog).value = ''
          find('[name=pvz_address]', dialog).value = ''
          return
        }
        const points = await api('pvz_points', { city: item.city || 'Москва', provider: prov })
        box.hidden = false
        box.innerHTML =
          `<label>Пункт выдачи (ПВЗ)<select id="pvz-select">${points.map((p, i) => `<option value="${i}">${esc(p.address)} · ${esc(p.eta)} (${money(p.cost)})</option>`).join('')}</select></label>`
        const applyPvz = () => {
          const p = points[+find('#pvz-select', dialog).value] || points[0]
          if (p) {
            find('[name=pvz_code]', dialog).value = p.code
            find('[name=pvz_address]', dialog).value = p.address
          }
        }
        find('#pvz-select', dialog)?.addEventListener('change', applyPvz)
        applyPvz()
      }
      find('[name=delivery_provider]', dialog)?.addEventListener('change', loadPvz)
    }
    form('#act', async (data) => {
      const result = await api(action, { ...data, listing: id })
      dialog.close()
      if (action === 'send') location.assign('/messages?dialog=' + result.dialog)
      else if (action === 'order') location.assign('/orders')
      else toast('Жалоба передана модератору')
    })
  })
}
export function company() {
  const item = page.entry,
    info = item.profile
  const rating = item.reviews.length
    ? (item.reviews.reduce((total, review) => total + review.rating, 0) / item.reviews.length).toFixed(1)
    : 'нет оценок'
  const parentHtml = item.parent_company
    ? `<p class="muted">Дилерская сеть: <a href="/company/${item.parent_company.id}"><b>${esc(item.parent_company.name)}</b></a></p>`
    : ''
  const childrenHtml = item.children?.length
    ? `<div class="panel"><h3>Филиалы и подразделения сети (${item.children.length})</h3>${item.children.map((ch) => `<div class="item row"><a class="grow" href="/company/${ch.id}"><b>${esc(ch.name)}</b></a><span class="muted">${esc(ch.address || '')}</span></div>`).join('')}</div>`
    : ''
  find('#company').innerHTML =
    `${info.cover ? `<img class="cover" src="/photo/${esc(info.cover)}/large" alt="Обложка">` : ''}${info.logo ? `<img class="mini" src="/photo/${esc(info.logo)}/small" alt="Логотип">` : ''}${parentHtml}<p>${esc(info.address)} · ${esc(info.hours)} · ${esc(info.phone)}</p><p class="prose">${esc(info.branches)}</p><p>${esc(info.special)}</p><p>Команда: ${esc(item.team.join(', '))}</p><div class="row">${info.address ? `<a class="ghost" href="https://yandex.ru/maps/?text=${encodeURIComponent(info.address)}" target="_blank" rel="noopener">На карте ↗</a>` : ''}<a class="ghost" href="/map?layer=companies">Все филиалы на карте</a>${button('Оставить отзыв', 'id="review"')}<b>★ ${rating}</b></div>${childrenHtml}${item.reviews.map((review) => `<p>${esc(review.name)} · ${review.rating}/5 · ${esc(review.body)}</p>`).join('')}`
  click('#review', () => {
    if (!requireLogin()) return
    modal(
      'Ваш отзыв',
      `<form class="stack" id="review-form">${input('rating', 'Оценка', 5, 'number', 'min="1" max="5" required')}${area('body', 'Текст')}${submit('На проверку')}</form>`,
    )
    form('#review-form', async (data) => {
      await api('review', { ...data, company: item.id })
      dialog.close()
      toast('Отзыв на проверке')
    })
  })
}
export async function collection() {
  const compare = page.mode === 'compare'
  const items = await api('collection', { kind: compare ? 'compare' : 'favorite' })
  screen.innerHTML = `<h1>${compare ? 'Сравнение' : 'Избранное'}</h1><section class="cards">${items.map(card).join('') || empty('Добавляйте объявления из поиска')}</section>`
  if (compare && items.length) {
    const keys = new Set(items.flatMap((item) => Object.keys(item.attrs)))
    screen.insertAdjacentHTML(
      'beforeend',
      `<h2>Различия</h2><div class="panel scroll"><table><tr><th>Параметр</th>${items.map((item) => `<th>${esc(item.title)}</th>`).join('')}</tr>${['Цена', 'Год', 'Пробег', ...keys].map((key) => `<tr><th>${esc(key)}</th>${items.map((item) => `<td>${esc({ Цена: money(item.price), Год: item.year, Пробег: item.km }[key] ?? item.attrs[key] ?? '—')}</td>`).join('')}</tr>`).join('')}</table></div>`,
    )
  }
  marks()
}
export async function map() {
  const filters = { ...page.filters, offset: '' }
  const [{ items }, companiesPoints] = await Promise.all([
    api('search', filters),
    api('companies_map', { q: filters.q || '' }).catch(() => []),
  ])
  const located = items.filter((item) => item.lat != null && item.lon != null)
  let layer = params.get('layer') || 'all'
  const centerLatInit = Number(filters.lat) || (located[0]?.lat ?? companiesPoints[0]?.lat ?? 55.75)
  const centerLonInit = Number(filters.lon) || (located[0]?.lon ?? companiesPoints[0]?.lon ?? 37.62)
  const radiusKm = Number(filters.radius) || 100
  const tileUrl = state.settings?.map_tile_url || ''
  const tileAttr = state.settings?.map_attribution || ''

  screen.innerHTML = `<h1>Предложения и организации на карте</h1>
  <div class="panel stack">
    <form id="radius" class="formgrid">
      ${input('lat', 'Широта центра', centerLatInit, 'number', 'step="any"')}
      ${input('lon', 'Долгота центра', centerLonInit, 'number', 'step="any"')}
      ${input('radius', 'Радиус, км', radiusKm, 'number', 'min="1"')}
      ${submit('Поиск в радиусе')}
    </form>
    <div class="row">
      ${button(`Всё вместе (${located.length + companiesPoints.length})`, 'data-map-layer="all"', `chip ${layer === 'all' ? 'active' : ''}`)}
      ${button(`Объявления (${located.length})`, 'data-map-layer="offers"', `chip ${layer === 'offers' ? 'active' : ''}`)}
      ${button(`Организации и филиалы (${companiesPoints.length})`, 'data-map-layer="companies"', `chip ${layer === 'companies' ? 'active' : ''}`)}
      <span class="spacer"></span>
      ${button('+', 'id="zoom-in"', 'chip')}
      ${button('−', 'id="zoom-out"', 'chip')}
      ${button('Центр', 'id="recenter"', 'chip')}
    </div>
    <div class="mapview interactive-map" id="imap">
      <div class="map-tiles" id="map-tiles"></div>
      <div class="map-radius" id="map-radius"></div>
      <div class="map-markers" id="map-markers"></div>
      <div class="map-hud" id="map-hud"></div>
    </div>
    ${tileAttr ? `<small class="muted">${esc(tileAttr)}</small>` : '<small class="muted">Офлайн-подложка ТАКТ · чтобы включить внешние тайлы (OSM / 2ГИС / Яндекс), задайте URL в CMS → Настройки и интеграции.</small>'}
  </div>
  <div class="cards">${located.map(card).join('') || empty()}</div>`
  form('#radius', (data) => location.assign(path('/map', { ...filters, ...data })))

  const host = find('#imap')
  const tilesEl = find('#map-tiles')
  const markersEl = find('#map-markers')
  const radiusEl = find('#map-radius')
  const hudEl = find('#map-hud')

  let zoom = radiusKm <= 25 ? 11 : radiusKm <= 100 ? 9 : radiusKm <= 500 ? 6 : 4
  let latC = centerLatInit
  let lonC = centerLonInit

  const latToY = (lat, z) => {
    const rad = Math.max(-85, Math.min(85, lat)) * (Math.PI / 180)
    const n = 2 ** z
    return ((1 - Math.log(Math.tan(rad) + 1 / Math.cos(rad)) / Math.PI) / 2) * n * 256
  }
  const lonToX = (lon, z) => ((lon + 180) / 360) * (2 ** z) * 256
  const yToLat = (y, z) => {
    const n = Math.PI - (2 * Math.PI * y) / ((2 ** z) * 256)
    return (180 / Math.PI) * Math.atan(0.5 * (Math.exp(n) - Math.exp(-n)))
  }
  const xToLon = (x, z) => (x / ((2 ** z) * 256)) * 360 - 180

  let clusters = []
  function render() {
    const w = host.clientWidth || 720
    const h = host.clientHeight || 420
    const cx = lonToX(lonC, zoom)
    const cy = latToY(latC, zoom)

    if (tileUrl) {
      const txMin = Math.floor((cx - w / 2) / 256)
      const txMax = Math.floor((cx + w / 2) / 256)
      const tyMin = Math.max(0, Math.floor((cy - h / 2) / 256))
      const maxT = 2 ** zoom - 1
      const tyMax = Math.min(maxT, Math.floor((cy + h / 2) / 256))
      const imgs = []
      for (let ty = tyMin; ty <= tyMax; ty++) {
        for (let tx = txMin; tx <= txMax; tx++) {
          const wrapX = ((tx % (2 ** zoom)) + (2 ** zoom)) % (2 ** zoom)
          const left = Math.round(tx * 256 - (cx - w / 2))
          const top = Math.round(ty * 256 - (cy - h / 2))
          const src = tileUrl.replace('{z}', zoom).replace('{x}', wrapX).replace('{y}', ty)
          imgs.push(`<img class="map-tile" src="${esc(src)}" alt="" style="left:${left}px;top:${top}px">`)
        }
      }
      tilesEl.innerHTML = imgs.join('')
    } else {
      tilesEl.innerHTML = ''
    }

    // Radius circle overlay in pixels
    const metersPerPx = (156543.03392 * Math.cos((centerLatInit * Math.PI) / 180)) / (2 ** zoom)
    const rPx = Math.max(8, (radiusKm * 1000) / metersPerPx)
    const rx = lonToX(centerLonInit, zoom) - (cx - w / 2)
    const ry = latToY(centerLatInit, zoom) - (cy - h / 2)
    radiusEl.style.left = `${rx - rPx}px`
    radiusEl.style.top = `${ry - rPx}px`
    radiusEl.style.width = `${rPx * 2}px`
    radiusEl.style.height = `${rPx * 2}px`

    // Screen-space marker clustering for offers and/or organizations
    clusters = []
    const visibleOffers = layer === 'companies' ? [] : located
    const visibleCompanies = layer === 'offers' ? [] : companiesPoints
    for (const item of visibleOffers) {
      const px = lonToX(item.lon, zoom) - (cx - w / 2)
      const py = latToY(item.lat, zoom) - (cy - h / 2)
      if (px < -40 || py < -40 || px > w + 40 || py > h + 40) continue
      let cluster = clusters.find((c) => !c.company && Math.hypot(c.px - px, c.py - py) < 54)
      if (!cluster) {
        cluster = { px, py, items: [], company: false }
        clusters.push(cluster)
      }
      cluster.items.push(item)
    }
    for (const org of visibleCompanies) {
      const px = lonToX(org.lon, zoom) - (cx - w / 2)
      let py = latToY(org.lat, zoom) - (cy - h / 2)
      if (px < -40 || py < -40 || px > w + 40 || py > h + 40) continue
      if (clusters.some((c) => Math.hypot(c.px - px, c.py - py) < 36)) py -= 34
      clusters.push({ px, py, items: [org], company: true })
    }
    markersEl.innerHTML = clusters
      .map((c, idx) =>
        c.company
          ? `<button class="pinpoint company-pin" data-group="${idx}" style="left:${c.px}px;top:${c.py}px">${esc(c.items[0].name)}</button>`
          : c.items.length > 1
            ? `<button class="cluster-pin" data-group="${idx}" style="left:${c.px}px;top:${c.py}px"><span>${c.items.length}</span></button>`
            : `<button class="pinpoint" data-group="${idx}" style="left:${c.px}px;top:${c.py}px">${esc(money(c.items[0].price))}</button>`,
      )
      .join('')
    hudEl.textContent = `Z${zoom} · ${latC.toFixed(3)}, ${lonC.toFixed(3)} · R ${radiusKm} км`
  }

  let drag = null
  host.addEventListener('pointerdown', (e) => {
    if (e.target.closest('button')) return
    drag = { x: e.clientX, y: e.clientY, cx: lonToX(lonC, zoom), cy: latToY(latC, zoom) }
    host.setPointerCapture(e.pointerId)
  })
  host.addEventListener('pointermove', (e) => {
    if (!drag) return
    lonC = xToLon(drag.cx - (e.clientX - drag.x), zoom)
    latC = yToLat(drag.cy - (e.clientY - drag.y), zoom)
    render()
  })
  host.addEventListener('pointerup', () => (drag = null))
  host.addEventListener('wheel', (e) => {
    e.preventDefault()
    zoom = Math.max(3, Math.min(16, zoom + (e.deltaY < 0 ? 1 : -1)))
    render()
  }, { passive: false })

  click('#zoom-in', () => { zoom = Math.min(16, zoom + 1); render() })
  click('#zoom-out', () => { zoom = Math.max(3, zoom - 1); render() })
  click('#recenter', () => { latC = centerLatInit; lonC = centerLonInit; render() })
  click('[data-map-layer]', (node) => {
    layer = node.dataset.mapLayer
    all('[data-map-layer]').forEach((b) => b.classList.toggle('active', b === node))
    render()
  })
  markersEl.addEventListener('click', (e) => {
    const node = e.target.closest('[data-group]')
    if (!node) return
    const group = clusters[+node.dataset.group]
    if (!group) return
    if (group.company) {
      const org = group.items[0]
      modal(
        org.name,
        `<div class="stack"><p><b>${esc(roles[org.kind] || org.kind)}</b>${org.rating ? ` · ★ ${org.rating}` : ''} · Предложений: ${org.listings_count || 0}</p><p>${esc(org.address || '')}</p><p>${esc(org.phone || '')}</p><div class="row"><a class="button accent" href="/company/${org.company_id}">Витрина организации</a><a class="chip" target="_blank" rel="noopener" href="https://yandex.ru/maps/?pt=${org.lon},${org.lat}&z=15">Яндекс ↗</a></div></div>`,
      )
      return
    }
    if (group.items.length > 1 && zoom < 13) {
      latC = group.items[0].lat
      lonC = group.items[0].lon
      zoom = Math.min(16, zoom + 2)
      render()
      return
    }
    modal(
      group.items.length > 1 ? `Объявления в точке (${group.items.length})` : group.items[0].title,
      group.items
        .map(
          (item) =>
            `<div class="item row"><img class="mini" src="${image(item)}" alt=""><div class="grow"><b><a href="/offer/${item.id}">${esc(item.title)}</a></b><p>${money(item.price)} · ${esc(item.city)}</p></div><a class="chip" target="_blank" rel="noopener" href="https://yandex.ru/maps/?pt=${item.lon},${item.lat}&z=14">Яндекс ↗</a></div>`,
        )
        .join(''),
    )
  })
  window.addEventListener('resize', render)
  render()
}
