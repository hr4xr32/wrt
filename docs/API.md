# HTTP API

Публичные HTML-маршруты: `/`, `/category/{slug}`, `/search`, `/catalog`, `/offer/{id}`, `/company/{id}`, `/page/{slug}`, `/map`. `GET /health` выполняет запрос к БД. `robots.txt` и `sitemap.xml` генерируются сервером. В демо индексация запрещена.

Далее имена обозначают `POST /api/{имя}`. Передавайте JSON-объект, `Content-Type: application/json`, браузерный `Origin`, равный `PUBLIC_URL`. Небраузерный клиент без Origin передаёт `X-Takt: 1`. Сессия хранится в HttpOnly-cookie `takt`. Успех — HTTP 200 с JSON. При ошибке команды — `{"error":"описание"}` и 400 (данные), 401 (вход), 403 (права), 404 (нет записи), 429 (пауза), 500/502 (БД/шлюз). Для ошибки данных фида возвращается сохранённый отчёт **HTTP 200, `count:0,error`**; проверяйте поле `error`. Ошибки низкоуровневых лимитов/формата тела могут быть текстовыми. Максимальный размер JSON-тела 2 МиБ. Все суммы в целых рублях. ID записей числовые, фото и счета — UUID.

## Пример: вход, черновик и поиск

Команды для локального демо, нужен `jq`. Cookie-файл приватный, удаляется при выходе из shell.

```sh
jar=$(mktemp); trap 'rm -f "$jar"' EXIT
call() { curl -fsS -c "$jar" -b "$jar" -H 'X-Takt: 1' -H 'Content-Type: application/json' -d "$2" "http://localhost:8080/api/$1"; }
code=$(call code '{"phone":"70000000008"}' | jq -r .demoCode)
call login "{\"phone\":\"70000000008\",\"code\":\"$code\",\"consent\":true,\"name\":\"Продавец\"}"
call save '{"status":"draft","category":"cars","title":"Toyota Camry"}'
call mine '{}'
call search '{"category":"cars","f_Кузов":"Седан","max":10000000,"sort":"low"}'
call logout '{}'
```

## Команды и поля

Расширенные контракты с примерами: [CRM и статистика](ANALYTICS.md), [планировщик импорта](SYNC.md), [управление промокодами и скидка в счёте](PROMOS.md), [публичные URL](LANDING.md).

Карточка модели из `models` содержит число доступных `versions`. `POST /api/versions` принимает `model_id` или `make, model`, `POST /api/version` — запись или переключение видимости администратором. Контракт и команды в `ARCHITECTURE.md`. Пример импорта в `examples/versions.json`. В CSV и XML поле `versions` содержит сериализованный JSON-массив. Пропуск поля не удаляет старые версии. Новые версии импортирует только администратор.

`POST /api/garage` требует входа. `{}` возвращает список моделей, `{"model":42}` сохраняет одобренную модель, `{"model":42,"remove":true}` убирает её из личного гаража. Лимит — 20 моделей. Операции возвращают обновлённый список. Для подбора передавайте ID в `search.fits` вместе с `category` равной `parts` или `tires`.

Параметр `q` ищет до восьми слов по тексту объявления. `make` и `model` сравниваются отдельно по полному нормализованному значению. `count` — число всех совпадений до применения `offset`, в том числе на пустой странице.

Для счёта со `state:"paid"` проверяйте `issue`: непустое значение означает, что оплата подтверждена, но услуга не оказана. После устранения причины владелец счёта вызывает `settle` с `id` и `retry:true`. Повторно платить не нужно. В демо администратор также может оформить `refund` за неоказанную услугу. В рабочем режиме возврат требует отдельного процесса у провайдера; CMS автоматически его не выполняет.

Необязательные поля в квадратных скобках. Если не указано обратное, список без аргументов принимает `{}`. Доступ проверяет сервер, а не JS.

| Операция | Вход → результат |
| --- | --- |
| `init`, `code`, `login`, `logout` | Контекст витрины, пользователя и организаций; `phone` → код в SMS (в демо `demoCode`); `phone,code,consent:true,[name]` → cookie; завершение сессии |
| `profile`, `delete_account`, `alerts` | `name,[email,marketing]` заменяет профиль; `confirm:"УДАЛИТЬ"` деактивирует личный аккаунт; `alerts` помечает прочитанными |
| `models`, `company`, `compatibility` | `[q,kind,make,offset]` → до 80 моделей; `id` → публичная компания; `listing` → модели для детали или колеса |
| `search` | `[q,category,make,model,city,seller_type,company,id,except,min,max,from,to,km,lat,lon,radius,fits,f_Название,sort,offset]` → `{count,items}` до 24. Год от/до, пробег до, радиус в км (центр строками), `fits` — ID модели, `f_` — точное значение атрибута. Сортировки `smart` (по умолчанию), `date,low,high,km,popular` |
| `propose`, `model`, `catalog_import` | `kind,make,model,[aliases,specs]` → заявка; те же поля и `[id]` → утверждение/редактирование администратором. Пакет `format,payload` → `{count}` |
| `save` | `title,category,[id,company,status,description,make,model,year,km,vin,city,lat,lon,price,stock,attrs,media,fits]` → `{id}`. Полная замена, не PATCH. Для `draft` достаточны категория и заголовок; для `pending` (по умолчанию) нужны город, положительная цена и остаток (по умолчанию 1); для транспорта марка, модель и год. `attrs` — строковые значения полей из `init.categories`, `media` — до 16 UUID, `fits` — до 100 ID моделей |
| `mine`, `history`, `transition`, `contact` | Личные объявления; `id` → снимки; `id,status,[reason]` → `archived/sold`, либо `published/rejected` из очереди модератором; `id` → телефон и учёт раскрытия |
| `mark`, `collection`, `subscribe`, `unsubscribe` | `id,kind,[remove:true]`, где kind=`favorite/compare`; `kind` → список; `filters` объект поиска → подписка; `id` → отписка |
| `organization`, `office`, `member`, `bulk` | `name,kind,[company,about,phone,address,hours,special,branches,logo,cover]`, kind=`dealer/shop/service`; `company` → кабинет; `company,phone,access` (`editor/support`) или `company,remove` с ID сотрудника; `company,ids` → массовая архивация |
| `import`, `retry` | `company,format,payload,[sync:true]` → `{count,archived}` или отчёт ошибки; `company,id` → повтор сохранённого пакета |
| `send`, `dialogs`, `read`, `block` | `listing` или `dialog`, `body` и/или `photo` UUID → `{dialog}`; последние 100 диалогов; `dialog` → последние 200 сообщений и прочтение независимо от позиции в списке; `dialog,[remove:true]` → блокировка/снятие |
| `report`, `review` | `body` и `listing` либо `message`; `company,body,rating` от 1 до 5 → очередь |
| `order`, `orders`, `fulfill` | `listing,quantity` → резерв; список; `id,[cancel:true]` → исполнение продавцом или отмена |
| `payments`, `buy`, `settle`, `use_credit`, `refund` | История и остатки; `request` UUID, `product` код, `[company,annual:true]` для плана или `[listing]` для `boost/renew` → `{id,amount,url}`. `id,[success:true]` сверяет оплату (флаг только в демо); `listing` расходует поднятие; `id` → администратор возвращает демопакет |
| `dashboard`, `resolve`, `rate` | Очереди по роли; `id` закрывает жалобу; `uid,company,approve` решение по отзыву |
| `category`, `access`, `company_status` | `slug,title,fields,active_limit,period_limit,vehicle,enabled` (`fields` = объект из `text`, `number` или массива значений); `id,role,[days]` (пропуск, `null` или `""` сохраняют блокировку, 0 снять, -1 бессрочно, 1–36500 срок в днях); `id,enabled` |
| `plan`, `service`, `page`, `ad` | `code,title,monthly,capacity,seats,branches,feed,analytics`; `code,title,price`; `slug,title,body,menu,indexed`; `[id],title,sponsor,url,erid,active` |
| `geocode` | `address` → `{lat,lon}`; в демо усредняются координаты объявлений выбранного города |

`code` отвечает HTTP 429 при слишком частой отправке на номер или исчерпании лимита адреса либо площадки. Настройки — в `INTEGRATIONS.md`.

При смене плана `settle` засчитывает остаток фактически уплаченной суммы с учётом годовой скидки, а не количество дней старого тарифа. Продление того же плана добавляет календарный месяц или год к действующему сроку. Результат — `office.valid_until`.

`POST /media` принимает непосредственно байты JPEG/PNG/WebP до 10 МиБ и 24 Мп, опционально `X-Masks: [[0.1,0.2,0.3,0.1]]` (левый край, верх, ширина и высота в долях ориентированного изображения). Ответ `{id,regions}` с координатами масок в пикселях. `GET /photo/{id}/small` или `/large`. `GET /events` с WebSocket Upgrade и cookie сообщает `messages`, после чего клиент запрашивает `read` для открытого диалога, затем `dialogs`. `POST /hooks/yookassa` принимает уведомления о платеже; получение события само по себе не подтверждает оплату.

## Пакетный импорт

`payload` — **строка**, даже для JSON. UTF-8, до 2 000 строк. CSV с запятой и заголовками, XML `<feed><item>…</item></feed>`, JSON-массив объектов. Передавайте вложенные `attrs` и `specs` как JSON в строке для XML/CSV. Список `fits` — массив чисел или строка с разделителем `|`. Для товаров обязателен стабильный `external`, уникальный в компании. Повтор меняет ту же позицию. Нулевой `stock` или `status=sold` снимает товар. Отсутствие `sync` означает частичную загрузку. При полном снимке сохраняйте **весь** ассортимент с внешними ключами одной организации в одном пакете. Не дробите полный снимок на частичные `sync:true`.

```sh
# Выполнить после входа в демо под дилером 70000000003, используя функцию call выше.
call import "$(jq -n --rawfile payload examples/stock.csv '{company:1,format:"csv",payload:$payload,sync:false}')"
call office '{"company":1}'
```

Фиды передаются в API клиентом; сервер не скачивает произвольные URL. Единого расписания обмена и сервисных токенов нет. Отчёт содержит первую ошибку. Проверка `sync` выполняется только после успешной обработки всего пакета.

## Дерево категорий (миграция 0018)

- `init.categories` содержит доступные ветви в порядке обхода дерева. `root_slug` — корень, `path` и `titles` — коды и названия от корня до текущего узла включительно. В `parts` и `tires` объекты `fields` и `field_rules` объединены по именам сверху вниз. Для редактирования используйте локальные поля из `dashboard.categories` или `categories_export`, не результат `init`.
- `category` и `categories_import` принимают `parent_slug` (корень — `null` или пустая строка). Поля категорий задаются полностью. `categories_import.payload` — строка с JSON-массивом из 1–200 объектов в любом порядке. Цикл, повтор кода, неизвестный родитель и изменение товарного корня занятой ветки дают HTTP 400 без частичной записи. Корни `parts` и `tires` нельзя вложить в другой раздел. Исправление старых циклов требует обновления всех затронутых связей одним пакетом.
- `save` для потомков `parts` и `tires` принимает `fits` (ID моделей) и `fitment_details` (`model_id`, опционально `year_from`, `year_to`, `engine`, `axle`, `version_id`). Если оба поля пропущены при правке товара, связи сохраняются; пустые списки удаляют их. `compatibility` возвращает `family`: `part` для запчастей; в ветке шин `Диски` → `rim`, `Комплект` → `wheel`, иначе `tire` по полю `attrs.Вид`. Вне товарных ветвей привязки удаляются. При подборе `search` и `subscribe.filters` принимают `fits`, `fits_year`, `fits_engine`, `fits_axle`.
- `order` проверяет категорию в БД и резервирует доступное количество только для опубликованного товара. `fulfill` с `cancel: true` возвращает резерв нового заказа. У выключенной ветви нет публичных предложений даже по прямой ссылке.

## Дополнения API (миграция 0012)

- `POST /api/clone` (`{"id": 12}`) — дублирование собственного объявления (или объявления компании) в новый черновик с очисткой VIN и внешнего ключа и копированием применяемости `fitment`.
- `POST /api/export_data` (`{}`) — выгрузка персональных данных текущего пользователя (152-ФЗ): профиль, журнал согласий `consent_log`, объявления, гараж, подписки, заказы и платежи.
- `POST /api/auto_renew` (`{"company": 1, "enabled": true}`) — фиксация согласия владельца компании на автопродление подписки с записью в `consent_log` и `audit`.
- `POST /api/buy` — добавлены услуги `highlight` (выделение объявления на 7 дней, 290 ₽) и `extra_pack` (пакет из 5 дополнительных публикаций, 1990 ₽).
- `POST /api/expense` (`{"category": "sms", "title": "...", "amount": 1500}` или `{"id": 1, "delete": true}`) — учёт расходов на интеграции и инфраструктуру (только администратор).
- `POST /api/finance_export` (`{}`) — выгрузка финансового отчёта (платежи и расходы) в CSV (только администратор).
- `POST /api/settings` (`{"site_name": "ТАКТ", "yandex_metrika_id": "12345678", "support_email": "", "support_phone": ""}`) — управление системными настройками площадки и ID счётчика Яндекс Метрики (только администратор).
- `GET /ad/{id}` — учёт клика по активному рекламному баннеру в рамках расписания (`starts_at` / `expires_at`) и безопасный 302-редирект на HTTPS-ссылку.
- `POST /hooks/tbank` — вебхук Т-Банк EACQ с проверкой SHA-256 `Token` и сверкой через `GetState`.
- `POST /hooks/cloudpayments` — вебхук CloudPayments со сверкой через `/payments/find`.

## Дополнения API (миграция 0013)

- `POST /api/email_code` / `POST /api/email_login` — вход и регистрация по одноразовому коду на email (с 45-секундным интервалом и демо-кодом в `DEMO_MODE=true`).
- `POST /api/oauth_start` (`{"provider": "vk" | "yandex"}`), `GET /oauth/callback/{provider}`, `POST /api/oauth_demo` — авторизация через VK ID и Яндекс ID.
- `POST /api/notify_prefs`, `POST /api/push_subscribe`, `POST /api/push_unsubscribe`, `POST /api/notification_log` — управление каналами Email и Web Push и просмотр журнала отправок.
- `POST /api/role` / `POST /api/role_delete` — создание, изменение и удаление кастомных RBAC-ролей (право `roles`).
- `POST /api/search_reindex` — полная переиндексация активных объявлений в Meilisearch/OpenSearch (право `settings`).
