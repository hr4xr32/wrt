/** Upload only through the private processing endpoint and display its encoded result. */
import { find, click, button, modal, dialog, esc, toast, on } from './ui.js'

export async function upload(file, masks = []) {
  if (!file || file.size > 10485760) throw new Error('Нужно фото до 10 МБ')
  const response = await fetch('/media', {
    method: 'POST',
    headers: { 'X-Masks': JSON.stringify(masks), 'X-Takt': '1' },
    body: file,
  })
  const result = await response.json().catch(() => ({ error: 'Проверьте файл' }))
  if (!response.ok) throw new Error(result.error)
  return result
}
export function photoEditor(root, initial = []) {
  const photos = initial.map((id) => ({ id }))
  root.innerHTML =
    '<div class="stack"><label>Добавить фото · до 16 файлов JPEG, PNG или WebP<input type="file" multiple accept="image/jpeg,image/png,image/webp"></label><small>Номера скрываются автоматически. До публикации проверьте каждое фото и закройте пропущенные области.</small><div class="preview"></div></div>'
  function render() {
    find('.preview', root).innerHTML = photos
      .map(
        (photo, index) =>
          `<div><img src="/photo/${esc(photo.id)}/small" alt="Фото ${index + 1}">${button('Проверить', `data-edit="${index}"`, '')}${button('Удалить', `data-delete="${index}"`, 'danger')}</div>`,
      )
      .join('')
    click(
      '[data-delete]',
      (node) => {
        photos.splice(+node.dataset.delete, 1)
        render()
      },
      root,
    )
    click('[data-edit]', (node) => edit(photos[+node.dataset.edit]), root)
  }
  async function edit(photo) {
    modal(
      'Скрыть область',
      `<div class="photoeditor stack"><small>Нарисуйте прямоугольник поверх номера. Можно выделить несколько областей.</small><canvas></canvas><div class="row">${button('Сбросить новые маски', 'id="reset"')}${button('Готово', 'id="apply"', 'button accent')}</div></div>`,
    )
    const canvas = find('canvas', dialog),
      context = canvas.getContext('2d')
    const img = new Image()
    img.src = `/photo/${photo.id}/large`
    await img.decode()
    canvas.width = img.naturalWidth
    canvas.height = img.naturalHeight
    const masks = []
    let start
    function draw() {
      context.drawImage(img, 0, 0)
      context.fillStyle = '#1f2428'
      for (const [left, top, width, height] of masks)
        context.fillRect(
          left * canvas.width,
          top * canvas.height,
          width * canvas.width,
          height * canvas.height,
        )
    }
    draw()
    const point = (event) => {
      const rect = canvas.getBoundingClientRect()
      return [(event.clientX - rect.left) / rect.width, (event.clientY - rect.top) / rect.height].map(
        (value) => Math.min(1, Math.max(0, value)),
      )
    }
    canvas.onpointerdown = (event) => {
      canvas.setPointerCapture(event.pointerId)
      start = point(event)
    }
    canvas.onpointermove = (event) => {
      if (!start) return
      const [left, top] = point(event)
      draw()
      context.fillRect(
        start[0] * canvas.width,
        start[1] * canvas.height,
        (left - start[0]) * canvas.width,
        (top - start[1]) * canvas.height,
      )
    }
    canvas.onpointerup = (event) => {
      if (!start) return
      const [left, top] = point(event)
      const box = [
        Math.min(start[0], left),
        Math.min(start[1], top),
        Math.abs(left - start[0]),
        Math.abs(top - start[1]),
      ]
      if (box[2] && box[3]) masks.push(box)
      start = null
      draw()
    }
    click('#reset', () => {
      masks.length = 0
      draw()
    })
    click('#apply', async (node) => {
      node.disabled = true
      try {
        if (masks.length) {
          const file = await (await fetch(img.src)).blob()
          photo.id = (await upload(file, masks)).id
        }
        dialog.close()
        render()
      } finally {
        node.disabled = false
      }
    })
  }
  on(
    'input',
    'change',
    async (node) => {
      const files = [...node.files]
      if (files.length + photos.length > 16) throw new Error('До 16 фото')
      const controls = [...root.closest('form').querySelectorAll('button:not([type=button])')]
      controls.forEach((control) => (control.disabled = true))
      node.disabled = true
      try {
        for (const file of files) {
          toast('Обрабатываем фото…')
          const item = await upload(file)
          photos.push(item)
          render()
          toast(`Скрыто областей: ${item.regions.length}. Проверьте результат.`)
        }
      } finally {
        node.disabled = false
        node.value = ''
        controls.forEach((control) => (control.disabled = false))
      }
    },
    root,
  )
  render()
  return () => photos.map((photo) => photo.id)
}
