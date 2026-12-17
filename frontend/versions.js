/** Version browser and editor shared by the catalog and vehicle listing form. */
import { api, click, form, find, esc, input, button, submit, state, modal, dialog, toast, path } from './ui.js'

const labels = {
  generation: 'Поколение', body_index: 'Индекс кузова', restyling: 'Рестайлинг',
  designation: 'Модификация', trim: 'Комплектация', market: 'Рынок',
  year_from: 'Выпуск с', year_to: 'Выпуск по', body: 'Кузов', engine: 'Код двигателя',
  fuel: 'Двигатель', liters: 'Объём, л', hp: 'Мощность, л.с.', gearbox: 'Коробка',
  gears: 'Ступеней', drive: 'Привод', years: 'Модельные годы испытаний',
}
const transfers = ['generation','body_index','restyling','designation','trim','body','fuel','liters','hp','gearbox','drive']
const gearboxes = { A: 'Автомат', M: 'Механика', AM: 'Робот', AMS: 'Робот', CVT: 'Вариатор', SCV: 'Вариатор' }

function fields(version) {
  const output = {}
  for (const key of transfers) {
    let value = version.details[key]
    if (version.source === 'US EPA') {
      if (key === 'hp' || key === 'designation') continue
      if (key === 'gearbox') value = gearboxes[value]
    }
    if (value) output[labels[key]] = value
  }
  return output
}

function edit(model, version, refresh) {
  const current = version?.details || {}
  const controls = Object.entries(labels).filter(([key]) => key !== 'years').map(([key, label]) =>
    input(key, label, current[key], 'text', 'maxlength="120"')).join('')
  modal('Версия · ' + model.model, `<form id="edit-version" class="stack">${input('code', 'Уникальный код версии', version?.code, 'text', version ? 'readonly' : 'required maxlength="72"')}<div class="columns">${controls}</div>${submit('Сохранить версию')}</form>`)
  form('#edit-version', async data => {
    await api('version', { ...data, model_id: model.id })
    toast('Версия сохранена')
    await refresh()
  })
}

/** Render one approved model, its available configurations and optional management actions. */
export async function versions(model, apply) {
  const manage = !apply && state.user?.role === 'admin'
  const refresh = () => versions(model, apply)
  const list = await api('versions', model.id ? { model_id: model.id, all: manage } : { make: model.make, model: model.model })
  const spec = Object.entries(model.specs || {}).filter(([,val]) => val && typeof val !== 'object')
    .map(([key,val]) => `<dt>${esc(labels[key] || key)}</dt><dd>${esc(val)}</dd>`).join('')
  const entries = list.map((version,index) => {
    const details = version.details
    const title = [details.generation,details.body_index,details.restyling,details.designation,details.trim,details.liters && details.liters+' л',details.hp && details.hp+' hp',details.gearbox,details.drive].filter(Boolean).join(' · ')
    const rows = Object.entries(labels).filter(([key]) => details[key]).map(([key,label]) =>
      `<dt>${esc(key==='hp' && version.source==='US EPA' ? 'Мощность, hp (США)' : label)}</dt><dd>${esc(Array.isArray(details[key]) ? details[key].join(', ') : details[key])}</dd>`).join('')
    const filter = Object.fromEntries(['generation','body_index','trim','restyling'].filter(key => details[key]).map(key => ['f_'+labels[key],details[key]]))
    const controls = [
      apply && Object.keys(fields(version)).length ? button('Заполнить характеристики',`data-apply-version="${index}"`,'button accent') : '',
      !apply && Object.keys(filter).length ? `<a class="chip" href="${esc(path('/category/cars',{make:model.make,model:model.model,...filter}))}">Найти объявления</a>` : '',
      manage && version.source!=='US EPA' ? button('Изменить',`data-edit-version="${index}"`,'chip') : '',
      manage ? button(version.enabled?'Скрыть':'Вернуть',`data-toggle-version="${index}"`,'chip') : '',
    ].join('')
    return `<details class="item version"><summary>${esc(title)}${!version.enabled?' · Скрыто':''}</summary><small>${esc(version.source)} · ${esc(version.code)}</small><dl>${rows}</dl><div class="row">${controls}</div></details>`
  }).join('')
  modal(`${model.make} ${model.model}`, `<p>${esc(model.aliases)}</p>${spec ? `<dl>${spec}</dl>`:''}<small>${esc(model.source)}</small><div class="row"><h3 class="grow">Версии · ${list.length}</h3>${manage ? button('Добавить версию','id="add-version"','chip'):''}</div>${list.some(version=>version.source==='US EPA')?'<p class="muted">Данные EPA относятся к рынку США. Годы испытаний не означают непрерывный выпуск. Мощность в hp не переносится автоматически.</p>':''}${entries || '<p>Версий пока нет. Укажите характеристики вручную.</p>'}`)
  click('#add-version', () => edit(model,null,refresh))
  click('[data-edit-version]', node => edit(model,list[node.dataset.editVersion],refresh))
  click('[data-toggle-version]', async node => {
    const version = list[node.dataset.toggleVersion]
    await api('version',{id:version.id,enabled:!version.enabled})
    await refresh()
  })
  click('[data-apply-version]', node => {
    apply(fields(list[node.dataset.applyVersion]))
    dialog.close()
  })
}

/** Insert suggested values only into empty, compatible fields on the current form. */
export function versionPicker(root) {
  const form = find('#publish')
  root.insertAdjacentHTML('beforeend',button('Подобрать версию по марке и модели','id="pick-version"','chip'))
  click('#pick-version', async () => {
    const make = form.elements.make.value.trim(), model = form.elements.model.value.trim()
    if (!make || !model) throw new Error('Введите марку и модель')
    await versions({make,model}, details => {
      let count = 0
      for (const [key,value] of Object.entries(details)) {
        const entry = form.elements.namedItem('attr_'+key)
        if (!entry || entry.value) continue
        if (entry.options && ![...entry.options].some(option=>option.value===value)) continue
        entry.value = value
        if (entry.value) {
          entry.dispatchEvent(new Event('input',{bubbles:true}))
          count++
        }
      }
      toast(count ? `Заполнено полей: ${count}. Проверьте данные` : 'Нет подходящих пустых полей')
    })
  })
}
