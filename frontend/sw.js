self.addEventListener('push', (event) => {
  let payload = { title: 'ТАКТ', body: 'Новое уведомление', url: '/account?tab=alerts' }
  try {
    if (event.data) Object.assign(payload, event.data.json())
  } catch {
    if (event.data) payload.body = event.data.text()
  }
  event.waitUntil(
    self.registration.showNotification(payload.title || 'ТАКТ', {
      body: payload.body || '',
      data: { url: payload.url || '/account?tab=alerts' },
    }),
  )
})

self.addEventListener('notificationclick', (event) => {
  event.notification.close()
  const target = event.notification.data?.url || '/account?tab=alerts'
  event.waitUntil(self.clients.openWindow(target))
})
