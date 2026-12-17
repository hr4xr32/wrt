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
  const fallback = '/account?tab=alerts'
  const target = new URL(event.notification.data?.url || fallback, self.location.origin)
  event.waitUntil(self.clients.openWindow(target.origin === self.location.origin ? target.href : fallback))
})
