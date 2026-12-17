/** Browser entry point: load only the workspace needed for the current route. */
import { find, all, page, state, screen, dialog, icon, button, modal, click, api, login, marks, esc, error } from './ui.js'
import * as market from './market.js'

function syncBottomNav() {
  const p = location.pathname
  const activeHref =
    p === '/' || p.startsWith('/search') || p.startsWith('/category') || p.startsWith('/map')
      ? '/'
      : p.startsWith('/favorites')
        ? '/favorites'
        : p.startsWith('/sell')
          ? '/sell'
          : p.startsWith('/messages')
            ? '/messages'
            : p.startsWith('/account') || p.startsWith('/office') || p.startsWith('/admin')
              ? '/account'
              : ''
  for (const link of all('.bottom a')) {
    const active = link.getAttribute('href') === activeHref
    link.classList.toggle('active', active)
    if (active) link.setAttribute('aria-current', 'page')
    else link.removeAttribute('aria-current')
  }
}

dialog?.addEventListener('click', (event) => {
  if (event.target === dialog) dialog.close()
})

async function start() {
  syncBottomNav()
  Object.assign(state, await api('init'))
  if (state.user) {
    find('#username').textContent = state.user.name
    if (state.alerts.some((alert) => !alert.seen)) find('.profile').classList.add('unread')
  }
  click('[data-city]', market.city)
  click('#more', () => {
    modal(
      'Меню',
      `<nav class="mobile-menu-list" aria-label="Дополнительные разделы"><a href="/catalog">${icon('grid')}<span>Каталог марок</span>${icon('arrow')}</a><a href="/map">${icon('pin')}<span>Поиск на карте</span>${icon('arrow')}</a><a href="/compare">${icon('compare')}<span>Сравнение</span>${icon('arrow')}</a><a href="/billing">${icon('plus')}<span>Тарифы и услуги</span>${icon('arrow')}</a><a href="/orders">${icon('person')}<span>Заказы</span>${icon('arrow')}</a>${button(`${icon('pin')}<span>Выбрать город</span>`, 'id="region"', 'ghost full')}</nav>`,
    )
    click('#region', market.city)
  })
  if (['home', 'search'].includes(page.mode)) market.market()
  else if (['offer', 'company', 'catalog', 'map'].includes(page.mode)) await market[page.mode]()
  else if (screen) {
    if (!state.user) {
      screen.innerHTML = `<section class="panel narrow"><h1>Войдите в ТАКТ</h1><p>Управляйте объявлениями, общайтесь с продавцами и сохраняйте поиски.</p>${button('Войти в ТАКТ', 'id="enter"', 'button accent')}</section>`
      click('#enter', login)
      login()
      return
    }
    if (['favorites', 'compare'].includes(page.mode)) await market.collection()
    else if (page.mode === 'login') location.replace('/account')
    else if (page.mode === 'admin') await (await import('./admin.js')).admin()
    else if (['billing', 'messages', 'orders'].includes(page.mode))
      await (await import('./deals.js'))[page.mode]()
    else await (await import('./workspace.js'))[page.mode]()
  }
  marks()
}
start().catch((reason) => {
  if (screen)
    screen.innerHTML = `<div class="panel"><h2>Раздел недоступен</h2>${esc(reason.message)} <a href="/">На главную</a></div>`
  else error(reason)
})
window.addEventListener('unhandledrejection', (event) => error(event.reason))
