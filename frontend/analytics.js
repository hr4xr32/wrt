/** Company office: render a UTC activity report and a shared queue of chat leads. */
import {
  api, area, button, click, dialog, empty, esc, find, form, modal, select, status, submit, toast,
} from './ui.js'

const stages = { new: 'Новый', working: 'В работе', won: 'Сделка', lost: 'Отказ' }
const measures = { views: 'Просмотры', contacts: 'Открытия телефона', chats: 'Новые чаты' }
const quantity = (value) => value == null ? '—' : value.toLocaleString('ru')
const utc = (value) => new Date(value).toLocaleDateString('ru', { timeZone: 'UTC' })
const time = (value) => new Date(value).toLocaleString('ru', { dateStyle: 'short', timeStyle: 'short' })
const styles = `<style>
  .insights {margin-top:16px;overflow-wrap:anywhere;font-variant-numeric:tabular-nums}
  .insights h2,.insights h3 {margin:0}
  .insights .figures {display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px}
  .insights .figure {background:var(--canvas);color:var(--ink);border-radius:14px;text-align:left;padding:14px;line-height:1.3}
  .insights .figure[aria-pressed=true] {background:#442b20;color:var(--ink)}
  .insights .figure[aria-pressed=true] b {color:var(--accent)}
  .insights .figure b {display:block;font-size:clamp(18px,3vw,30px);margin-top:6px}
  .insights .chart {display:flex;gap:2px;align-items:end;height:100px;margin-top:18px;border-bottom:1px solid var(--line);
    background:repeating-linear-gradient(0deg,transparent 0 32px,var(--canvas) 32px 33px)}
  .insights .chart span {flex:1;position:relative;max-height:100%;background:var(--accent);border-radius:4px 4px 0 0}
  .insights .chart small {position:absolute;bottom:100%;left:50%;transform:translateX(-50%);white-space:nowrap;font-size:11px}
  .insights .chart span:last-child {background:var(--signal)}
  .insights .chart .unknown {background:var(--line)}
  .insights summary {cursor:pointer;font-weight:800}
  .insights table {table-layout:fixed}
  .insights th,.insights td {min-width:0;text-align:right;padding:10px 4px}
  .insights :is(th,td):first-child {text-align:left;width:38%}
  .insights .lead-stage {border-radius:8px;padding:4px 10px;background:var(--canvas)}
  .insights .lead-stage.new {background:#372a23;color:var(--accent)}
  .insights .lead-stage.working {background:#fff2d6;color:#57431b}
  .insights .lead-stage.won {background:var(--accent);color:var(--black)}
  .insights .preview-note {white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
  @media(max-width:580px){
    .insights [data-report] h2,.insights .lead-actions .grow {flex-basis:100%}
    .insights [data-days] {flex:1;padding:0 6px}
    .insights .lead-actions a,.insights .lead-actions button {flex:1}
    .insights .figure {padding:10px 6px;font-size:12px;display:grid;align-content:space-between}
    .insights th,.insights td {font-size:12px;padding:10px 2px}
    .insights :is(th,td):first-child {width:35%}
    .insights :is(th,td):nth-child(2) {width:26%}
    .insights :is(th,td):last-child {width:16%}
    .insights td .chip {padding:0 6px}
    .insights .chart {gap:1px}
  }
</style>`

function pager(offset, size, count) {
  if (!offset && count <= size) return ''
  return `<div class="row">
    ${button('← Назад', `data-offset="${Math.max(0, offset - size)}" ${offset ? '' : 'disabled'}`, 'chip')}
    <small class="grow">${Math.min(offset + 1, count)}–${Math.min(offset + size, count)} из ${count}</small>
    ${button('Далее →', `data-offset="${offset + size}" ${offset + size < count ? '' : 'disabled'}`, 'chip')}
  </div>`
}

function breakdown(rows, byDay) {
  const title = byDay ? 'День · UTC' : 'Объявление'
  return `<table aria-label="${title}"><thead><tr><th>${title}</th><th>Просмотры</th><th>Телефон</th><th>Чаты</th></tr></thead>
    <tbody>${rows.map((item) => `<tr>
      <td>${byDay ? utc(item.day) : `<b>${esc(item.title)}</b><br><small>№ ${item.listing} · ${esc(status[item.status])}</small>`}</td>
      <td>${quantity(item.views)}</td><td>${quantity(item.contacts)}</td>
      <td>${!byDay && item.chats ? button(`${quantity(item.chats)} ↗`, `data-listing="${item.listing}" aria-label="Все чаты: ${esc(item.title)}"`, 'chip') : quantity(item.chats)}</td>
    </tr>`).join('')}</tbody></table>`
}

function chart(root, report, measure) {
  const { daily, totals } = report
  const peak = Math.max(1, ...daily.map((row) => row[measure]))
  root.innerHTML = `<div class="figures">${Object.entries(measures).map(([key, label]) =>
    button(`${label}<b>${quantity(totals[key])}</b>`, `data-measure="${key}" aria-pressed="${key === measure}"`, 'figure'),
  ).join('')}</div>
    <div class="chart" role="img" aria-label="${measures[measure]} по дням. Точные значения в таблице ниже.">
      ${daily.map((row) => `<span title="${utc(row.day)} · ${quantity(row[measure])}" class="${row[measure] == null ? 'unknown' : ''}"
        style="height:${row[measure] == null ? '3px' : 100 * row[measure] / peak + '%'}">
        ${daily.length === 7 && peak < 10000 ? `<small>${quantity(row[measure])}</small>` : ''}</span>`).join('')}
    </div>
    <div class="row muted"><small class="grow">${utc(daily[0].day)}</small><small>Сегодня · ${utc(daily.at(-1).day)}</small></div>`
  click('[data-measure]', (node) => {
    chart(root, report, node.dataset.measure)
    find('[aria-pressed=true]', root).focus({ preventScroll: true })
  }, root)
}

function leadCard(lead, team) {
  const assigned = lead.assignee ? team[lead.assignee] || 'Сотрудник недоступен' : 'Без ответственного'
  return `<article class="item stack">
    <div class="row"><div class="grow"><b>${esc(lead.customer)}</b>
      <small class="lead-stage ${esc(lead.stage)}">${esc(stages[lead.stage])}</small></div>
      <small>${lead.last_sent ? time(lead.last_sent) : ''}</small></div>
    <div>${esc(lead.title)} <small>№ ${lead.listing}</small></div>
    ${lead.note ? `<p class="muted preview-note">${esc(lead.note)}</p>` : ''}
    <div class="row lead-actions"><span class="grow">${esc(assigned)}</span>
      <a class="chip" href="/messages?dialog=${lead.dialog}">Чат${lead.unread ? ` · ${lead.unread}` : ''} ↗</a>
      ${button('Обработать', `data-edit="${lead.dialog}"`, 'button')}
    </div></article>`
}

function edit(company, lead, team, reload) {
  modal('Карточка клиента', `<form class="stack" id="lead-editor">
    <p style="overflow-wrap:anywhere"><b>${esc(lead.customer)}</b> · ${esc(lead.title)}</p>
    ${select('stage', 'Этап', stages, lead.stage, '')}
    ${select('assignee', 'Ответственный', team, lead.assignee, 'Без ответственного')}
    ${area('note', 'Заметка для команды', lead.note, 'maxlength="1000" rows="4"')}
    <small>Покупатель не увидит эту заметку. Не записывайте личные данные.</small>
    ${submit('Сохранить')}
  </form>`)
  form('#lead-editor', async ({ stage, assignee, note }, node) => {
    await api('lead_update', {
      company, dialog: lead.dialog, version: lead.version, stage, assignee: assignee || null, note,
    })
    if (dialog.contains(node)) dialog.close()
    toast('Карточка сохранена')
    await reload()
  }, dialog)
}

async function load(root, action, data, render, retry) {
  root.innerHTML = '<p role="status">Загрузка…</p>'
  const pending = root.firstChild
  let result
  try {
    result = await api(action, data)
  } catch (reason) {
    if (root.firstChild !== pending) return
    root.innerHTML = `<p class="notice warning" role="alert">${esc(reason.message)}</p>${button('Повторить')}`
    click('button', retry, root)
    return
  }
  if (root.firstChild === pending) render(result)
}

/** Mount the Clients tab in an empty element using the authenticated office response. */
export async function insights(firm, root) {
  const company = firm.id
  if (!firm.active || !firm.analytics) {
    root.innerHTML = `<section class="panel stack"><h2>Клиенты</h2>
      <p>${firm.active ? 'В тариф не входят аналитика и работа с лидами.' : 'Срок действия тарифа истёк.'}</p>
      <div class="row">${firm.access === 'owner' ? `<a class="button accent" href="/billing?company=${company}">Выбрать тариф</a>` : 'Обратитесь к владельцу компании.'}
      <a class="chip" href="/messages">Открыть диалоги</a></div></section>`
    return
  }
  root.innerHTML = `${styles}<div class="insights stack">
    ${firm.access !== 'support' ? '<section class="panel stack" data-report></section>' : ''}
    <section class="panel stack" data-clients></section></div>`
  const report = find('[data-report]', root)
  const clients = find('[data-clients]', root)

  function showLeads(filters = {}, listing = null, offset = 0) {
    const reload = () => showLeads(filters, listing, offset)
    return load(clients, 'leads', { company, ...filters, listing: listing?.listing, offset }, (result) => {
      const team = Object.fromEntries(result.team.map((person) => [person.uid, person.name]))
      clients.innerHTML = `<div class="row"><h2 class="grow">Лиды из чата · ${result.count}</h2>${button('Обновить', 'data-refresh', 'chip')}</div>
        <small>За всё время · по последнему сообщению</small>
        ${listing ? `<div class="row notice"><span class="grow">${esc(listing.title)} · № ${listing.listing}</span>${button('Все объявления', 'data-clear', 'chip')}</div>` : ''}
        <div class="formgrid">
          ${select('stage', 'Этап', stages, filters.stage, 'Все этапы')}
          ${select('assignee', 'Ответственный', { 0: 'Без ответственного', ...team }, filters.assignee, 'Вся команда')}
        </div>
        ${result.items.length ? `<div>${result.items.map((item) => leadCard(item, team)).join('')}</div>` : empty('Подходящих диалогов нет')}
        ${pager(offset, 20, result.count)}`
      click('[data-refresh]', reload, clients)
      click('[data-clear]', () => showLeads(filters), clients)
      click('[data-offset]', (node) => showLeads(filters, listing, +node.dataset.offset), clients)
      for (const field of clients.querySelectorAll('select')) {
        field.onchange = () => showLeads({ ...filters, [field.name]: field.value || null }, listing)
      }
      click('[data-edit]', (node) => {
        const lead = result.items.find((item) => item.dialog === +node.dataset.edit)
        edit(company, lead, team, () => showLeads(filters, listing, result.items.length === 1 ? 0 : offset))
      }, clients)
    }, reload)
  }

  function showReport(days = 7, offset = 0) {
    return load(report, 'metrics', { company, days, offset }, (result) => {
      report.innerHTML = `<div class="row"><h2 class="grow">Спрос на объявления</h2>
        ${[7, 30, 90].map((period) => button(`${period} дней`, `data-days="${period}" aria-pressed="${period === days}"`, period === days ? 'active chip' : 'chip')).join('')}
        </div><div class="stack" data-chart></div>
        <small>Дни по UTC. Просмотры и открытия телефона учитываются с ${utc(result.tracked_since)}. Прочерк — нет данных. Чат учитывается один раз, по первому сообщению покупателя.</small>
        <details><summary>Показатели по дням</summary><div class="scroll" style="max-height:360px">${breakdown(result.daily.slice().reverse(), true)}</div></details>
        <h3>Объявления с активностью · ${result.count}</h3>
        ${result.count ? breakdown(result.items, false) : empty('За этот период активности нет')}
        ${pager(offset, 10, result.count)}`
      chart(find('[data-chart]', report), result, 'views')
      click('[data-days]', (node) => showReport(+node.dataset.days), report)
      click('[data-offset]', (node) => showReport(days, +node.dataset.offset), report)
      click('[data-listing]', async (node) => {
        await showLeads({}, result.items.find((item) => item.listing === +node.dataset.listing))
        clients.scrollIntoView({ block: 'start' })
      }, report)
    }, () => showReport(days, offset))
  }

  await Promise.all([report && showReport(), showLeads()])
}
