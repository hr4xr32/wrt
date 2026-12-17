/** Inventory schedules and import reports for dealer and shop owners in the company workspace. */
import { api, button, check, click, esc, find, form, input, select, submit, toast } from './ui.js'

const time = (value) => new Date(value).toLocaleString('ru')
const examples = {
  'demo-dealer': 'Демо · автомобиль',
  'demo-shop': 'Демо · запчасть',
  'demo-error': 'Демо · ошибка во второй строке',
}

function reportRow({ at, source, sync, report }) {
  const result = report.error
    ? `<p class="danger">Не загружено: ${esc(report.error)}</p>`
    : `<p>Получено: ${report.count} · без изменений: ${report.unchanged} · в архив: ${report.archived}</p>`
  return `<div class="item"><b>${time(at)}</b> · ${report.manual ? 'Вручную' : 'По расписанию'} · ${esc(source)} · ${sync ? 'полный снимок' : 'обновление'}${result}</div>`
}

/** Mount controls for a numeric company ID in a dedicated workspace element. */
export async function syncPanel(company, root) {
  let timer
  let busy = false

  async function refresh(action = 'sync_status', fields = {}) {
    if (busy || !root.isConnected) return
    clearTimeout(timer)
    busy = true
    try {
      const data = await api(action, { company, ...fields })
      render(data)
      if (action === 'sync_save') toast('Расписание включено')
      if (action === 'sync_run') toast('Запуск поставлен в очередь')
      if (action === 'sync_stop') toast('Синхронизация остановлена')
    } catch (reason) {
      if (!root.childElementCount) {
        root.innerHTML = `<p class="danger">${esc(reason.message)}</p>${button('Повторить', 'data-reload')}`
        click('[data-reload]', () => refresh(), root)
      } else toast(reason.message)
    } finally {
      busy = false
    }
  }

  function render({ allowed, demo, sources, schedule, reports }) {
    const active = schedule?.enabled
    const pending = schedule?.manual || schedule?.running
    const options = Object.fromEntries(sources.map(({ id, format }) => [
      id, `${demo ? examples[id] : id} · ${format.toUpperCase()}`,
    ]))
    const available = sources.some(({ id }) => id === schedule?.source)
    const status = pending
      ? (schedule.running ? 'Идёт загрузка…' : 'В очереди…')
      : active ? `Следующая загрузка: ${time(schedule.next_run)}` : 'Расписание выключено'
    const settings = `<form class="stack" data-sync-form>
      <div class="formgrid">${select('source', 'Источник', options, schedule?.source || sources[0]?.id, 'Выберите источник', 'required')}
      ${input('minutes', 'Период, минут', schedule?.minutes ?? 60, 'number', 'required min="5" max="1440"')}</div>
      ${check('sync', 'Полный снимок: архивировать отсутствующие позиции с внешним ключом', schedule?.sync)}
      <small>По умолчанию обновляются только строки из фида. В полном снимке нужен весь ассортимент компании.</small>
      <div class="row">${submit(active ? 'Сохранить расписание' : 'Включить расписание')}</div>
    </form>`
    let controls = settings
    if (!allowed) controls = '<p>Для загрузки нужен действующий тариф с импортом.</p>'
    else if (!sources.length) controls = '<p>Попросите оператора подключить источник для вашей компании.</p>'
    else if (pending) controls = ''
    root.innerHTML = `<section class="stack">
      <h2>Синхронизация остатков</h2>
      <div role="status"><b>${status}</b>${schedule ? `<p>${esc(schedule.source)} · ${schedule.minutes} мин · ${schedule.sync ? 'полный снимок' : 'обновление'}</p>` : ''}</div>
      ${schedule && !available ? '<p class="danger">Сохранённый источник недоступен.</p>' : ''}
      ${controls}
      <div class="row">
        ${allowed && available && !pending ? button('Запустить сейчас', 'data-run') : ''}
        ${active || pending ? button('Остановить', 'data-stop') : ''}
        ${button('Обновить отчёт', 'data-reload', 'chip')}
      </div>
      ${allowed && available && !pending ? '<small>Ручной запуск использует сохранённые настройки. Он не включает остановленное расписание.</small>' : ''}
      <h3>Последние загрузки</h3>
      ${reports.map(reportRow).join('') || '<p class="muted">Загрузок ещё не было.</p>'}
    </section>`
    form('[data-sync-form]', async (fields) => {
      if (fields.sync && !confirm('В снимке есть все позиции компании? Отсутствующие товары с внешним ключом будут архивированы.')) return
      await refresh('sync_save', { source: fields.source, minutes: Number(fields.minutes), sync: !!fields.sync })
    }, root)
    click('[data-run]', () => refresh('sync_run'), root)
    click('[data-stop]', () => refresh('sync_stop'), root)
    click('[data-reload]', () => refresh(), root)
    if (pending || active) {
      const delay = pending ? 1500 : Math.max(2500, Date.parse(schedule.next_run) - Date.now() + 1500)
      timer = setTimeout(() => refresh(), delay)
    }
    find('[data-sync-form]', root)?.addEventListener('input', () => {
      clearTimeout(timer)
      const run = find('[data-run]', root)
      if (run) run.disabled = true
    })
  }
  await refresh()
}
