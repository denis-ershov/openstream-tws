const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

const I18N = {
  ru: {
    'login.subtitle': 'Torrent Watch Service · Rust-шлюз к трекерам',
    'login.username': 'Логин',
    'login.password': 'Пароль',
    'login.submit': 'Войти',
    'login.protectionHint': 'Защита от перебора паролей и CSRF активны.',
    'tabs.search': 'Поиск',
    'tabs.trackers': 'Трекеры',
    'tabs.history': 'История',
    'tabs.parser': 'Парсер',
    'tabs.clients': 'API',
    'tabs.system': 'Система',
    'history.title': 'История релизов и лента изменений',
    'history.openRss': 'RSS 2.0 ↗',
    'history.openChangesJson': 'Changes JSON ↗',
    'history.openRecentJson': 'Recent JSON ↗',
    'history.eventsTitle': 'События изменений (SQLite WAL)',
    'history.recentTitle': 'Недавние обнаруженные раздачи',
    'history.emptyEvents': 'Событий изменений пока нет. Выполните поиск — новые и обновлённые раздачи появятся здесь автоматически.',
    'history.emptyRecent': 'В истории пока нет раздач.',
    'parser.title': 'Парсер метаданных v2.0',
    'parser.placeholder': 'Вставьте название раздачи (например: Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.TrueHD.Atmos.7.1.DV-FLUX)',
    'parser.submit': 'Разобрать',
    'parser.samples': 'Примеры:',
    'parser.confidence': 'Уверенность',
    'clients.endpointsTitle': 'Прямые адреса и спецификации',
    'clients.endpointsHint': 'Открываются напрямую в новой вкладке с вашей текущей сессией',
    'theme.groupLabel': 'Тема оформления',
    'theme.system': 'Как в системе',
    'theme.systemLight': 'Как в системе (сейчас светлая)',
    'theme.systemDark': 'Как в системе (сейчас тёмная)',
    'theme.light': 'Светлая тема',
    'theme.dark': 'Тёмная тема',
    'trackers.toggleLabel': 'Включить или выключить трекер {name}',
    'toast.trackerEnabled': 'Трекер «{name}» включён',
    'toast.trackerDisabled': 'Трекер «{name}» выключен',
    'actions.clearCache': 'Сбросить кэш',
    'actions.logout': 'Выйти',
    'actions.copy': 'Копировать',
    'actions.cancel': 'Отмена',
    'actions.save': 'Сохранить',
    'actions.delete': 'Удалить',
    'actions.reveal': 'Показать',
    'actions.hide': 'Скрыть',
    'actions.configure': 'Настроить',
    'actions.test': 'Тест',
    'actions.testing': 'Тест...',
    'actions.relogin': 'Перелогин',
    'actions.resetCooldown': 'Сбросить паузу',
    'actions.diagnose': 'Диагностика',
    'actions.topic': 'Топик ↗',
    'search.placeholder': 'Например: Harry Potter 2026 или Гарри Поттер 2026',
    'search.imdbPlaceholder': 'IMDb ID (tt...)',
    'search.bypassCache': 'Без кэша',
    'search.submit': 'Найти',
    'search.searching': 'Ищем...',
    'search.empty': 'Введите запрос, чтобы проверить поиск и фильтрацию по всем включённым трекерам.',
    'search.noResults': 'По выбранным фильтрам ничего не найдено.',
    'search.fromCache': 'Из кэша',
    'search.live': 'Живой поиск',
    'search.partial': 'Частично (лимит времени)',
    'search.shown': 'Показано',
    'search.of': 'из',
    'search.seeders': 'Сиды',
    'search.season': 'Сезон',
    'search.ep': 'Серии',
    'search.subtitles': 'Субтитры',
    'search.updated': 'Обновляется',
    'search.duplicates': '+{n} дубл.',
    'filters.dedupe': 'Убрать дубли (infoHash)',
    'filters.quality': 'Качество',
    'filters.hdr': 'HDR / Цвет',
    'filters.audio': 'Озвучка',
    'filters.audioRu': 'Русская (RU)',
    'filters.audioDub': 'Дубляж (DUB)',
    'filters.audioMvo': 'Многоголосая (MVO)',
    'filters.audioDvo': 'Двухголосая (DVO)',
    'filters.audioOrig': 'Оригинал (ENG)',
    'filters.studio': 'Студия',
    'filters.studioPlaceholder': 'LostFilm, Movie Dubbing...',
    'filters.tracker': 'Трекер',
    'filters.allTrackers': 'Все включённые',
    'filters.sort': 'Сортировка',
    'filters.sortSeeders': 'По сидам',
    'filters.sortSize': 'По размеру ↓',
    'filters.sortSizeAsc': 'По размеру ↑',
    'filters.sortDate': 'По дате',
    'filters.minSeeders': 'Мин. сидов',
    'filters.subtitles': 'С субтитрами',
    'filters.onlyVideo': 'Только видео',
    'filters.reset': 'Сбросить фильтры',
    'filters.any': 'Любое',
    'trackers.title': 'Трекеры',
    'trackers.refresh': 'Обновить статус',
    'trackers.status': 'Статус',
    'trackers.enabled': 'Включён',
    'trackers.disabled': 'Выключен',
    'trackers.auth': 'Авторизация',
    'trackers.authSession': 'есть сессия',
    'trackers.authRequired': 'требуется',
    'trackers.authPublic': 'публичный',
    'trackers.mirror': 'Зеркало',
    'trackers.proxy': 'Прокси',
    'trackers.direct': 'напрямую',
    'trackers.latency': 'Задержка',
    'trackers.avgLatency': 'ср.',
    'trackers.tlsDisabled': 'TLS-проверка отключена',
    'trackers.summaryAvailable': 'Доступны',
    'trackers.summaryAttention': 'Требуют внимания',
    'trackers.summaryUnavailable': 'Недоступны',
    'trackers.summaryDisabled': 'Отключены / Не проверены',
    'trackers.session.none': 'нет сессии',
    'trackers.session.active': 'сессия активна',
    'trackers.session.expired': 'сессия истекла',
    'trackers.session.manual_cookie': 'ручной cookie',
    'access.available': 'Онлайн',
    'access.authentication_required': 'Нужен вход',
    'access.session_expired': 'Сессия истекла',
    'access.rate_limited': 'Лимит 429',
    'access.captcha_required': 'Капча',
    'access.challenge_required': 'JS-проверка',
    'access.access_denied': 'Доступ 403',
    'access.network_error': 'Ошибка сети',
    'access.parse_error': 'Ошибка парсинга',
    'access.unknown': 'Не проверен',
    'hint.captcha_required': 'Сайт запросил CAPTCHA. Автоматический поиск приостановлен. Проверьте доступ на сайте.',
    'hint.challenge_required': 'Трекер запросил проверку браузера. Откройте диагностику и проверьте доступ на сайте.',
    'hint.session_expired': 'Нажмите «Перелогин» или обновите Cookie в настройках трекера.',
    'hint.authentication_required': 'Укажите логин/пароль или ручной Cookie в настройках трекера.',
    'hint.rate_limited': 'Слишком частые запросы — действует временная пауза, снизьте лимит req/min.',
    'hint.access_denied': 'Трекер отказал в доступе (HTTP 403). Проверьте права учётной записи.',
    'clients.changesTitle': 'Changes API · SSE · RSS',
    'clients.changesDesc': 'Инкрементальные события (SQLite WAL), потоковый SSE-поиск и RSS:',
    'clients.opsTitle': 'OpenAPI 3.1 & Prometheus',
    'clients.opsDesc': 'Спецификация API и метрики мониторинга:',
    'clients.mcpTitle': 'AI Agents (MCP Server)',
    'clients.mcpDesc': 'Встроенный JSON-RPC 2.0 MCP-сервер (Streamable HTTP):',
    'sys.historyReleases': 'Релизов в SQLite',
    'sys.historyEvents': 'Событий изменений',
    'toast.cooldownReset': 'Пауза трекера «{name}» сброшена',
    'diag.title': 'Диагностика трекера',
    'diag.running': 'Диагностика...',
    'autotest.title': 'Автотест трекеров',
    'autotest.configure': 'Настроить',
    'autotest.runNow': 'Проверить все сейчас',
    'autotest.running': 'Проверка...',
    'autotest.enabled': 'Включить фоновый автотест',
    'autotest.includeDisabled': 'Проверять выключенные',
    'autotest.autoRelogin': 'Авто-перелогин при SessionExpired',
    'autotest.interval': 'Интервал (мин, 5–1440)',
    'autotest.mode': 'Режим проверки',
    'autotest.modeSearch': 'Тестовый поиск (search)',
    'autotest.modeDiagnose': 'Диагностика зеркал и шлюза (diagnose)',
    'autotest.query': 'Тестовый запрос',
    'autotest.autoDisable': 'Авто-отключение после N провалов (0 = выкл)',
    'autotest.scope': 'Выбор трекеров (если не отмечено ни одного — проверяются все)',
    'autotest.persistHint': 'Настройки сохраняются в state.json и применяются сразу без перезапуска.',
    'autotest.statusOn': 'Включён · каждые {min} мин · режим: {mode} · прогонов: {runs} · последний: {ok}/{total} OK ({ms} мс)',
    'autotest.statusOff': 'Выключен · прогонов: {runs} · доступен ручной запуск',
    'autotest.saved': 'Настройки автотеста сохранены',
    'autotest.done': 'Автотест завершён: {ok}/{total} работают ({ms} мс)',
    'feed.title': 'Автономный Tracker Feed Engine',
    'feed.runNow': 'Опросить сейчас',
    'feed.running': 'Опрос...',
    'feed.statusLine': 'Интервал: {sec}с · Прогонов: {runs} · Последний сбор: {count} раздач ({ok}/{total} трекеров)',
    'feed.disabled': 'Фоновый планировщик отключён (TWS_FEED_INTERVAL_SECS=0). Можно запускать вручную.',
    'webhooks.title': 'Webhooks и подписки на события',
    'webhooks.hint': 'HMAC-SHA256 подпись (X-TWS-Signature-256) · SSRF-защита',
    'webhooks.namePlaceholder': 'Название (напр. AniSync)',
    'webhooks.filterPlaceholder': 'Фильтр названия (опц.)',
    'webhooks.secretPlaceholder': 'HMAC-секрет (опц.)',
    'webhooks.create': 'Добавить',
    'webhooks.empty': 'Подписок webhook пока нет.',
    'webhooks.created': 'Webhook создан',
    'webhooks.deleted': 'Webhook удалён',
    'webhooks.testOk': 'Тестовый webhook доставлен (HTTP {code})',
    'webhooks.outboxTitle': 'Очередь доставок (SQLite Outbox)',
    'webhooks.retry': 'Повторить',
    'webhooks.requeued': 'Доставка #{id} поставлена на повтор',
    'adapters.title': 'Декларативные YAML-адаптеры (Hot-Reload)',
    'adapters.desc': 'Добавляйте кастомные трекеры (ID ≥ 100) без пересборки сервиса. Зеркала проходят SSRF-валидацию.',
    'adapters.placeholder': 'Выберите шаблон выше или вставьте YAML-спецификацию адаптера...',
    'adapters.save': 'Сохранить и применить',
    'adapters.reload': 'Перезагрузить YAML',
    'adapters.saved': 'Адаптер «{slug}» сохранён и подключён без перезапуска',
    'adapters.reloaded': 'YAML-адаптеры перезагружены ({count})',
    'modal.gateway': 'Внешний транспортный шлюз (опционально)',
    'modal.gatewayToken': 'Токен внешнего шлюза (Bearer, опционально)',
    'modal.gatewayTokenPlaceholder': 'Оставьте пустым, чтобы не менять',
    'modal.feedInterval': 'Интервал Feed Engine (сек, 0 — глобальный)',
    'modal.clearCookie': 'Очистить сохранённые cookie и авто-сессию',
    'health.ok': 'Работает',
    'health.degraded': 'Ошибки',
    'health.circuit_open': 'Пауза (CB)',
    'health.disabled': 'Выключен',
    'health.unknown': 'Не проверен',
    'clients.anisyncTitle': 'AniSync (Prowlarr API)',
    'clients.anisyncDesc': 'Drop-in замена Prowlarr (поддерживает ?includeMetadata=true):',
    'clients.nativeTitle': 'TWS Native API v1',
    'clients.nativeDesc': 'Структурированный поиск с фильтрами качества, HDR, озвучек и студий:',
    'clients.torznabTitle': 'Sonarr / Radarr (Torznab)',
    'clients.torznabDesc': 'Агрегированный Torznab XML для *arr и qBittorrent:',
    'clients.newKeyTitle': 'Новый API-ключ создан',
    'clients.newKeyHint': 'Сохраните ключ сейчас. В хранилище он зашифрован AES-256-GCM и скрыт по умолчанию.',
    'clients.apiKeysTitle': 'API-ключи',
    'clients.keyNamePlaceholder': 'Название ключа (напр. AniSync)',
    'clients.createKey': 'Создать ключ',
    'clients.created': 'Создан',
    'clients.lastUsed': 'Использован',
    'clients.neverUsed': 'ещё не использовался',
    'security.title': 'Состояние безопасности',
    'security.revokeAll': 'Завершить все сессии',
    'security.openDetails': 'Подробнее',
    'security.bannerRisk': 'Обнаружены критические настройки безопасности (слабый пароль или ключ шифрования по умолчанию).',
    'security.grade.good': 'Защищено',
    'security.grade.warn': 'Есть рекомендации',
    'security.grade.risk': 'Требует внимания',
    'security.check.csrf': 'CSRF-защита',
    'security.check.rateLimit': 'Лимит входа (5 / 15м)',
    'security.check.encrypted': 'Шифрование AES-256-GCM',
    'security.check.cookies': 'Защищённые cookie (HTTPS)',
    'security.check.sessions': 'Активных сессий',
    'security.warn.weak_admin_password': 'Используется слабый или стандартный пароль администратора. Задайте стойкий TWS_ADMIN_PASSWORD (≥ 12 символов).',
    'security.warn.default_master_key': 'Используется стандартный TWS_MASTER_KEY. Сгенерируйте уникальный 32-байтный ключ для шифрования секретов.',
    'security.warn.insecure_http_transport': 'Панель открыта по HTTP без TLS. В production разместите сервис за HTTPS-прокси и включите TWS_COOKIE_SECURE=true.',
    'security.warn.tracker_insecure_tls': 'На одном из трекеров отключена проверка TLS-сертификата (allow_insecure_tls).',
    'security.noWarnings': 'Критичных замечаний безопасности не обнаружено.',
    'sys.version': 'Версия',
    'sys.trackers': 'Трекеры',
    'sys.cacheEntries': 'Записей в кэше',
    'sys.cacheTtl': 'TTL кэша',
    'sys.sec': 'с',
    'sys.ms': 'мс',
    'logs.title': 'Журнал событий и аудита',
    'logs.filterAll': 'Все события',
    'logs.filterSecurity': 'Безопасность',
    'logs.filterErrors': 'Предупреждения и ошибки',
    'logs.refresh': 'Обновить',
    'logs.empty': 'Событий пока нет',
    'logLevel.info': 'Инфо',
    'logLevel.warn': 'Внимание',
    'logLevel.error': 'Ошибка',
    'logTarget.security': 'Безопасность',
    'logTarget.cache': 'Кэш',
    'logTarget.system': 'Система',
    'modal.title': 'Настройка трекера',
    'modal.enabled': 'Включён',
    'modal.mirrors': 'Зеркала (по одному URL в строке; локальные IP запрещены)',
    'modal.proxy': 'Прокси (HTTP/SOCKS5, опционально)',
    'modal.insecureTls': 'Игнорировать ошибки SSL-сертификата (для трекеров с истёкшим TLS)',
    'modal.timeout': 'Таймаут (сек)',
    'modal.rpm': 'Лимит запросов / мин',
    'modal.username': 'Логин (для приватных)',
    'modal.password': 'Новый пароль (пусто — не менять)',
    'modal.cookie': 'Ручной Cookie (напр. bb_session=... для RuTracker)',
    'modal.cookiePlaceholder': 'Оставьте пустым, чтобы не менять',
    'toast.copied': 'Скопировано в буфер обмена',
    'toast.cacheCleared': 'Кэш очищен',
    'toast.trackerSaved': 'Настройки трекера сохранены',
    'diag.skipped': 'Пропущено во время паузы',
    'trackers.gatewayBlocked': 'Шлюз отключён политикой сервера. Доступны только прямые запросы.',
    'trackers.gatewayTokenError': 'Токен шлюза не читается. Обновите его в настройках.',
    'trackers.gatewayAllowed': 'Шлюз разрешён',
    'trackers.searchBudget': 'На весь поиск отведено {total} с, на один запрос задано {request} с. Действует общий лимит.',
    'trackers.temporaryFailure': 'Сервис временно недоступен. Дождитесь окончания паузы.',
    'diag.stage.login': 'Вход',
    'diag.stage.search': 'Поиск',
    'diag.stage.feed': 'Лента',
    'diag.stage.deadline': 'Истекло время поиска',
    'diag.stage.adapter': 'Адаптер',
    'diag.stage.client': 'Соединение',
    'diag.stage.diagnose': 'Диагностика',
    'diag.stage.gatewayOk': 'Шлюз ответил',
    'diag.stage.gatewayFailed': 'Ошибка шлюза',
    'diag.home': 'Главная',
    'diag.probe': 'Проверка поиска',
    'toast.scopeRequired': 'Выберите хотя бы одно право',
    'toast.keyCreated': 'API-ключ создан',
    'toast.keyDeleted': 'API-ключ удалён',
    'toast.sessionsRevoked': 'Все сессии завершены',
    'toast.testOk': 'OK: найдено {count} раздач ({ms} мс)',
    'toast.testErr': 'Ошибка теста: {err}',
    'toast.reloginOk': 'Сессия обновлена ({mirror})',
  },
  en: {
    'login.subtitle': 'Torrent Watch Service · Rust tracker gateway',
    'login.username': 'Username',
    'login.password': 'Password',
    'login.submit': 'Sign in',
    'login.protectionHint': 'Brute-force rate limiting and CSRF protection are active.',
    'tabs.search': 'Search',
    'tabs.trackers': 'Trackers',
    'tabs.history': 'History',
    'tabs.parser': 'Parser',
    'tabs.clients': 'API',
    'tabs.system': 'System',
    'history.title': 'Release History & Change Feed',
    'history.openRss': 'RSS 2.0 ↗',
    'history.openChangesJson': 'Changes JSON ↗',
    'history.openRecentJson': 'Recent JSON ↗',
    'history.eventsTitle': 'Change Events (SQLite WAL)',
    'history.recentTitle': 'Recently Discovered Releases',
    'history.emptyEvents': 'No change events yet. Run a search — created and updated releases will appear here automatically.',
    'history.emptyRecent': 'No releases stored in history yet.',
    'parser.title': 'Metadata Parser v2.0',
    'parser.placeholder': 'Paste a release title (e.g. Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.TrueHD.Atmos.7.1.DV-FLUX)',
    'parser.submit': 'Parse',
    'parser.samples': 'Samples:',
    'parser.confidence': 'Confidence',
    'clients.endpointsTitle': 'Direct Endpoints & Specs',
    'clients.endpointsHint': 'Open directly in a new tab using your current admin session',
    'theme.groupLabel': 'Color theme',
    'theme.system': 'System default',
    'theme.systemLight': 'System default (currently light)',
    'theme.systemDark': 'System default (currently dark)',
    'theme.light': 'Light theme',
    'theme.dark': 'Dark theme',
    'trackers.toggleLabel': 'Toggle tracker {name}',
    'toast.trackerEnabled': 'Tracker "{name}" enabled',
    'toast.trackerDisabled': 'Tracker "{name}" disabled',
    'actions.clearCache': 'Clear cache',
    'actions.logout': 'Sign out',
    'actions.copy': 'Copy',
    'actions.cancel': 'Cancel',
    'actions.save': 'Save',
    'actions.delete': 'Delete',
    'actions.reveal': 'Reveal',
    'actions.hide': 'Hide',
    'actions.configure': 'Configure',
    'actions.test': 'Test',
    'actions.testing': 'Testing...',
    'actions.relogin': 'Relogin',
    'actions.resetCooldown': 'Reset pause',
    'actions.diagnose': 'Diagnose',
    'actions.topic': 'Topic ↗',
    'search.placeholder': 'e.g. Harry Potter 2026',
    'search.imdbPlaceholder': 'IMDb ID (tt...)',
    'search.bypassCache': 'Bypass cache',
    'search.submit': 'Search',
    'search.searching': 'Searching...',
    'search.empty': 'Enter a query to search and filter across all enabled trackers.',
    'search.noResults': 'No releases match the selected filters.',
    'search.fromCache': 'Cached',
    'search.live': 'Live search',
    'search.partial': 'Partial (deadline reached)',
    'search.shown': 'Shown',
    'search.of': 'of',
    'search.seeders': 'Seeders',
    'search.season': 'Season',
    'search.ep': 'Ep',
    'search.subtitles': 'Subtitles',
    'search.updated': 'Updating',
    'search.duplicates': '+{n} dupes',
    'filters.dedupe': 'Deduplicate (infoHash)',
    'filters.quality': 'Quality',
    'filters.hdr': 'HDR / Color',
    'filters.audio': 'Audio',
    'filters.audioRu': 'Russian (RU)',
    'filters.audioDub': 'Dubbed (DUB)',
    'filters.audioMvo': 'Multi-voice (MVO)',
    'filters.audioDvo': 'Dual-voice (DVO)',
    'filters.audioOrig': 'Original (ENG)',
    'filters.studio': 'Studio',
    'filters.studioPlaceholder': 'LostFilm, Movie Dubbing...',
    'filters.tracker': 'Tracker',
    'filters.allTrackers': 'All enabled',
    'filters.sort': 'Sort by',
    'filters.sortSeeders': 'Seeders',
    'filters.sortSize': 'Size ↓',
    'filters.sortSizeAsc': 'Size ↑',
    'filters.sortDate': 'Date',
    'filters.minSeeders': 'Min seeders',
    'filters.subtitles': 'Has subtitles',
    'filters.onlyVideo': 'Video only',
    'filters.reset': 'Reset filters',
    'filters.any': 'Any',
    'trackers.title': 'Trackers',
    'trackers.refresh': 'Refresh status',
    'trackers.status': 'Status',
    'trackers.enabled': 'Enabled',
    'trackers.disabled': 'Disabled',
    'trackers.auth': 'Auth',
    'trackers.authSession': 'session active',
    'trackers.authRequired': 'required',
    'trackers.authPublic': 'public',
    'trackers.mirror': 'Mirror',
    'trackers.proxy': 'Proxy',
    'trackers.direct': 'direct',
    'trackers.latency': 'Latency',
    'trackers.avgLatency': 'avg',
    'trackers.tlsDisabled': 'TLS verification disabled',
    'trackers.summaryAvailable': 'Available',
    'trackers.summaryAttention': 'Attention needed',
    'trackers.summaryUnavailable': 'Unavailable',
    'trackers.summaryDisabled': 'Disabled / Untested',
    'trackers.session.none': 'no session',
    'trackers.session.active': 'session active',
    'trackers.session.expired': 'session expired',
    'trackers.session.manual_cookie': 'manual cookie',
    'access.available': 'Online',
    'access.authentication_required': 'Auth required',
    'access.session_expired': 'Session expired',
    'access.rate_limited': 'Rate limited',
    'access.captcha_required': 'CAPTCHA',
    'access.challenge_required': 'JS challenge',
    'access.access_denied': 'HTTP 403',
    'access.network_error': 'Network error',
    'access.parse_error': 'Parse error',
    'access.unknown': 'Not tested',
    'hint.captcha_required': 'The site requires a CAPTCHA. Automatic search is paused. Check access on the site.',
    'hint.challenge_required': 'Browser verification required. Open diagnostics and check access on the site.',
    'hint.session_expired': 'Click "Relogin" or update the manual Cookie in tracker settings.',
    'hint.authentication_required': 'Configure username/password or a manual Cookie in tracker settings.',
    'hint.rate_limited': 'Too many requests — temporary cooldown active, consider lowering req/min.',
    'hint.access_denied': 'Tracker denied access (HTTP 403). Check account permissions.',
    'clients.changesTitle': 'Changes API · SSE · RSS',
    'clients.changesDesc': 'Incremental events (SQLite WAL), SSE streaming search and RSS feed:',
    'clients.opsTitle': 'OpenAPI 3.1 & Prometheus',
    'clients.opsDesc': 'OpenAPI specification and Prometheus monitoring metrics:',
    'clients.mcpTitle': 'AI Agents (MCP Server)',
    'clients.mcpDesc': 'Built-in JSON-RPC 2.0 MCP server (Streamable HTTP):',
    'sys.historyReleases': 'Releases in SQLite',
    'sys.historyEvents': 'Change events',
    'toast.cooldownReset': 'Cooldown reset for "{name}"',
    'diag.title': 'Tracker Diagnostics',
    'diag.running': 'Diagnosing...',
    'autotest.title': 'Tracker Auto-Test',
    'autotest.configure': 'Configure',
    'autotest.runNow': 'Test all now',
    'autotest.running': 'Testing...',
    'autotest.enabled': 'Enable background auto-test',
    'autotest.includeDisabled': 'Include disabled trackers',
    'autotest.autoRelogin': 'Auto-relogin on SessionExpired',
    'autotest.interval': 'Interval (min, 5–1440)',
    'autotest.mode': 'Check mode',
    'autotest.modeSearch': 'Test search (search)',
    'autotest.modeDiagnose': 'Mirror & gateway diagnostics (diagnose)',
    'autotest.query': 'Test query',
    'autotest.autoDisable': 'Auto-disable after N failures (0 = off)',
    'autotest.scope': 'Target trackers (leave all unchecked to test all)',
    'autotest.persistHint': 'Settings are persisted in state.json and applied immediately without restart.',
    'autotest.statusOn': 'Enabled · every {min} min · mode: {mode} · runs: {runs} · last: {ok}/{total} OK ({ms} ms)',
    'autotest.statusOff': 'Disabled · runs: {runs} · manual run available',
    'autotest.saved': 'Auto-test settings saved',
    'autotest.done': 'Auto-test finished: {ok}/{total} healthy ({ms} ms)',
    'feed.title': 'Autonomous Tracker Feed Engine',
    'feed.runNow': 'Poll now',
    'feed.running': 'Polling...',
    'feed.statusLine': 'Interval: {sec}s · Runs: {runs} · Last fetch: {count} releases ({ok}/{total} trackers)',
    'feed.disabled': 'Background scheduler disabled (TWS_FEED_INTERVAL_SECS=0). Manual trigger available.',
    'webhooks.title': 'Webhooks & Event Subscriptions',
    'webhooks.hint': 'HMAC-SHA256 signature (X-TWS-Signature-256) · SSRF protected',
    'webhooks.namePlaceholder': 'Name (e.g. AniSync)',
    'webhooks.filterPlaceholder': 'Title filter (opt.)',
    'webhooks.secretPlaceholder': 'HMAC secret (opt.)',
    'webhooks.create': 'Add',
    'webhooks.empty': 'No webhooks configured yet.',
    'webhooks.created': 'Webhook created',
    'webhooks.deleted': 'Webhook deleted',
    'webhooks.testOk': 'Test webhook delivered (HTTP {code})',
    'webhooks.outboxTitle': 'Delivery Queue (SQLite Outbox)',
    'webhooks.retry': 'Retry',
    'webhooks.requeued': 'Delivery #{id} queued for retry',
    'adapters.title': 'Declarative YAML Adapters (Hot-Reload)',
    'adapters.desc': 'Add custom trackers (ID >= 100) without rebuilding. Mirrors are SSRF-validated.',
    'adapters.placeholder': 'Pick a template above or paste a YAML adapter spec...',
    'adapters.save': 'Save & hot-reload',
    'adapters.reload': 'Reload YAML',
    'adapters.saved': 'Adapter "{slug}" saved & hot-reloaded',
    'adapters.reloaded': 'Declarative YAML adapters reloaded ({count})',
    'modal.gateway': 'External transport gateway (optional)',
    'modal.gatewayToken': 'External gateway token (Bearer, optional)',
    'modal.gatewayTokenPlaceholder': 'Leave empty to keep current',
    'modal.feedInterval': 'Feed Engine interval (sec, 0 = global)',
    'modal.clearCookie': 'Clear saved cookies and auto-session',
    'health.ok': 'Healthy',
    'health.degraded': 'Degraded',
    'health.circuit_open': 'Circuit Open',
    'health.disabled': 'Disabled',
    'health.unknown': 'Not tested',
    'clients.anisyncTitle': 'AniSync (Prowlarr API)',
    'clients.anisyncDesc': 'Drop-in Prowlarr replacement (supports ?includeMetadata=true):',
    'clients.nativeTitle': 'TWS Native API v1',
    'clients.nativeDesc': 'Structured search with quality, HDR, audio and studio filters:',
    'clients.torznabTitle': 'Sonarr / Radarr (Torznab)',
    'clients.torznabDesc': 'Aggregated Torznab XML for *arr apps and qBittorrent:',
    'clients.newKeyTitle': 'New API key created',
    'clients.newKeyHint': 'Copy this key now. It is encrypted with AES-256-GCM at rest and masked by default.',
    'clients.apiKeysTitle': 'API Keys',
    'clients.keyNamePlaceholder': 'Key name (e.g. AniSync)',
    'clients.createKey': 'Create key',
    'clients.created': 'Created',
    'clients.lastUsed': 'Last used',
    'clients.neverUsed': 'never',
    'security.title': 'Security Posture',
    'security.revokeAll': 'Revoke all sessions',
    'security.openDetails': 'Details',
    'security.bannerRisk': 'Critical security configuration detected (weak admin password or default master key).',
    'security.grade.good': 'Good',
    'security.grade.warn': 'Recommendations',
    'security.grade.risk': 'Action needed',
    'security.check.csrf': 'CSRF Protection',
    'security.check.rateLimit': 'Login Rate Limit (5 / 15m)',
    'security.check.encrypted': 'AES-256-GCM Secrets',
    'security.check.cookies': 'Secure Cookies',
    'security.check.sessions': 'Active sessions',
    'security.warn.weak_admin_password': 'Default or weak admin password is in use. Set a strong TWS_ADMIN_PASSWORD (≥ 12 chars).',
    'security.warn.default_master_key': 'Default TWS_MASTER_KEY is in use. Generate a unique 32-byte encryption key.',
    'security.warn.insecure_http_transport': 'Admin panel is served over HTTP. Put behind HTTPS and enable TWS_COOKIE_SECURE=true in production.',
    'security.warn.tracker_insecure_tls': 'One or more enabled trackers have TLS verification disabled (allow_insecure_tls).',
    'security.noWarnings': 'No critical security warnings.',
    'sys.version': 'Version',
    'sys.trackers': 'Trackers',
    'sys.cacheEntries': 'Cache entries',
    'sys.cacheTtl': 'Cache TTL',
    'sys.sec': 's',
    'sys.ms': 'ms',
    'logs.title': 'Audit & Event Logs',
    'logs.filterAll': 'All events',
    'logs.filterSecurity': 'Security only',
    'logs.filterErrors': 'Warnings & errors',
    'logs.refresh': 'Refresh',
    'logs.empty': 'No events yet',
    'logLevel.info': 'Info',
    'logLevel.warn': 'Warn',
    'logLevel.error': 'Error',
    'logTarget.security': 'Security',
    'logTarget.cache': 'Cache',
    'logTarget.system': 'System',
    'modal.title': 'Tracker settings',
    'modal.enabled': 'Enabled',
    'modal.mirrors': 'Mirrors (one URL per line; local IPs blocked)',
    'modal.proxy': 'Proxy (HTTP/SOCKS5, optional)',
    'modal.insecureTls': 'Ignore SSL certificate errors (for trackers with expired TLS)',
    'modal.timeout': 'Timeout (sec)',
    'modal.rpm': 'Rate limit / min',
    'modal.username': 'Username (private trackers)',
    'modal.password': 'New password (leave empty to keep)',
    'modal.cookie': 'Manual Cookie (e.g. bb_session=... for RuTracker)',
    'modal.cookiePlaceholder': 'Leave empty to keep current',
    'toast.copied': 'Copied to clipboard',
    'toast.cacheCleared': 'Cache cleared',
    'toast.trackerSaved': 'Tracker settings saved',
    'diag.skipped': 'Skipped during cooldown',
    'trackers.gatewayBlocked': 'Server policy blocks this gateway. Only direct requests are available.',
    'trackers.gatewayTokenError': 'The gateway token cannot be read. Update it in settings.',
    'trackers.gatewayAllowed': 'Gateway permitted',
    'trackers.searchBudget': 'Search has a {total} s total budget. The {request} s request timeout is capped by that budget.',
    'trackers.temporaryFailure': 'Service temporarily unavailable. Wait for the cooldown to end.',
    'diag.stage.login': 'Login',
    'diag.stage.search': 'Search',
    'diag.stage.feed': 'Feed',
    'diag.stage.deadline': 'Search timed out',
    'diag.stage.adapter': 'Adapter',
    'diag.stage.client': 'Connection',
    'diag.stage.diagnose': 'Diagnostics',
    'diag.stage.gatewayOk': 'Gateway OK',
    'diag.stage.gatewayFailed': 'Gateway failed',
    'diag.home': 'Home page',
    'diag.probe': 'Search probe',
    'toast.scopeRequired': 'Select at least one permission',
    'toast.keyCreated': 'API key created',
    'toast.keyDeleted': 'API key deleted',
    'toast.sessionsRevoked': 'All sessions revoked',
    'toast.testOk': 'OK: {count} releases found ({ms} ms)',
    'toast.testErr': 'Test failed: {err}',
    'toast.reloginOk': 'Session refreshed ({mirror})',
  },
};

let lang = localStorage.getItem('tws_lang') === 'en' ? 'en' : 'ru';

function t(key, vars = {}) {
  let str = I18N[lang]?.[key] ?? I18N.ru[key] ?? key;
  Object.entries(vars).forEach(([k, v]) => {
    str = str.replace(`{${k}}`, String(v));
  });
  return str;
}

function applyI18n() {
  document.documentElement.lang = lang;
  $$('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n);
  });
  $$('[data-i18n-placeholder]').forEach((el) => {
    el.placeholder = t(el.dataset.i18nPlaceholder);
  });
  $$('[data-i18n-title]').forEach((el) => {
    el.title = t(el.dataset.i18nTitle);
  });
  $$('[data-i18n-aria]').forEach((el) => {
    el.setAttribute('aria-label', t(el.dataset.i18nAria));
  });
  $$('.lang-btn').forEach((b) => b.classList.toggle('active', b.dataset.lang === lang));
  updateThemeButtons();
  updatePageTitle(currentTab);
  if (state.overview) {
    renderAutoTest();
    renderTrackers();
    renderHistory();
    renderClients();
    renderSystem(state.overview, state.logs);
    if (state.lastSearch) renderSearchOutcome(state.lastSearch);
  }
}

// --- Theme management (Modern Web Guidance: meta color-scheme + light-dark()) ---
const systemDarkMq = window.matchMedia('(prefers-color-scheme: dark)');

function getStoredTheme() {
  try {
    const v = localStorage.getItem('color-scheme');
    return v === 'light' || v === 'dark' ? v : 'system';
  } catch {
    return 'system';
  }
}

function applyTheme(mode, persist = true) {
  const meta = document.querySelector('meta[name="color-scheme"]');
  const normalized = mode === 'light' || mode === 'dark' ? mode : 'system';
  if (meta) {
    meta.content = normalized === 'system' ? 'light dark' : normalized;
  }
  if (persist) {
    try {
      if (normalized === 'system') {
        localStorage.removeItem('color-scheme');
      } else {
        localStorage.setItem('color-scheme', normalized);
      }
    } catch {
      // Ignore storage errors
    }
  }
  updateThemeButtons(normalized);
}

function updateThemeButtons(forcedMode) {
  const mode = forcedMode || getStoredTheme();
  const sysTitle = systemDarkMq.matches ? t('theme.systemDark') : t('theme.systemLight');
  $$('.theme-btn').forEach((btn) => {
    const val = btn.dataset.themeVal;
    const active = val === mode;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-pressed', String(active));
    if (val === 'system') {
      btn.title = sysTitle;
      btn.setAttribute('aria-label', sysTitle);
    } else if (val === 'light') {
      btn.title = t('theme.light');
      btn.setAttribute('aria-label', t('theme.light'));
    } else if (val === 'dark') {
      btn.title = t('theme.dark');
      btn.setAttribute('aria-label', t('theme.dark'));
    }
  });
}

systemDarkMq.addEventListener('change', () => updateThemeButtons());
window.addEventListener('storage', (e) => {
  if (e.key === 'color-scheme') {
    applyTheme(getStoredTheme(), false);
  }
});

// --- URL Routing (/search, /trackers, /history, /parser, /clients, /system) ---
const VALID_TABS = ['search', 'trackers', 'history', 'parser', 'clients', 'system'];
let currentTab = 'search';

function tabFromPath(pathname) {
  const seg = (pathname || '/').replace(/^\/+|\/+$/g, '').split('/')[0].toLowerCase();
  if (seg === 'logs') return 'system';
  if (seg === 'changes' || seg === 'recent') return 'history';
  if (seg === 'api') return 'clients';
  return VALID_TABS.includes(seg) ? seg : 'search';
}

function updatePageTitle(tabName) {
  const label = t(`tabs.${tabName}`);
  document.title = `${label} — OpenStream TWS`;
}

function switchTab(tabName, opts = {}) {
  const target = VALID_TABS.includes(tabName) ? tabName : 'search';
  currentTab = target;
  $$('.tab').forEach((el) => {
    const isActive = el.dataset.tab === target;
    el.classList.toggle('active', isActive);
    if (isActive) {
      el.setAttribute('aria-current', 'page');
    } else {
      el.removeAttribute('aria-current');
    }
  });
  $$('.tab-panel').forEach((p) => p.classList.toggle('active', p.id === `tab-${target}`));
  updatePageTitle(target);

  if (opts.push !== false) {
    const nextUrl = target === 'search' ? `/search${opts.search || ''}` : `/${target}`;
    if (window.location.pathname + window.location.search !== nextUrl) {
      history.pushState({ tab: target }, '', nextUrl);
    }
  }
}

window.addEventListener('popstate', () => {
  const tab = tabFromPath(window.location.pathname);
  switchTab(tab, { push: false });
  if (tab === 'search') {
    restoreSearchFromUrl(true);
  }
});

let state = {
  csrfToken: null,
  overview: null,
  trackers: [],
  apiKeys: [],
  revealedKeys: {},
  logs: [],
  historyEvents: [],
  historyNextCursor: 0,
  recentReleases: [],
  webhooks: [],
  autoTest: null,
  webhookOutbox: { pending: 0, delivered: 0, deadLetter: 0 },
  webhookDeliveries: [],
  catalogTemplates: [],
  declarativeAdapters: [],
  lastSearch: null,
};

function toast(msg) {
  const el = $('#toast');
  el.textContent = msg;
  el.classList.remove('hidden');
  clearTimeout(window.__toastTimer);
  window.__toastTimer = setTimeout(() => el.classList.add('hidden'), 3000);
}

function fmtBytes(bytes) {
  if (!bytes) return '—';
  const units = lang === 'ru' ? ['Б', 'КБ', 'МБ', 'ГБ', 'ТБ'] : ['B', 'KB', 'MB', 'GB', 'TB'];
  let n = bytes, i = 0;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i >= 3 ? 2 : 1)} ${units[i]}`;
}

function esc(s) {
  return String(s ?? '')
    .replace(/&/g, '&amp;').replace(/</g, '&lt;')
    .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

async function api(path, opts = {}) {
  const method = (opts.method || 'GET').toUpperCase();
  const headers = { 'Content-Type': 'application/json', ...(opts.headers || {}) };
  if (state.csrfToken && ['POST', 'PATCH', 'PUT', 'DELETE'].includes(method)) {
    headers['X-CSRF-Token'] = state.csrfToken;
  }
  const res = await fetch(path, { credentials: 'include', ...opts, headers });
  if (res.status === 401 && path !== '/api/admin/login') {
    showLogin();
    throw new Error('Unauthorized');
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

function showLogin() {
  $('#app-view').classList.add('hidden');
  $('#login-view').classList.remove('hidden');
}

function showApp() {
  $('#login-view').classList.add('hidden');
  $('#app-view').classList.remove('hidden');
}

async function loadAll() {
  const [overview, apiKeys, logs, changes, recent, webhooks, deliveriesRes, catalog, adapters] = await Promise.all([
    api('/api/admin/overview'),
    api('/api/admin/api-keys'),
    api('/api/admin/logs?limit=120'),
    api('/api/tws/v1/changes?cursor=0&limit=50').catch(() => ({ events: [], nextCursor: 0 })),
    api('/api/tws/v1/recent?limit=30').catch(() => ({ releases: [] })),
    api('/api/admin/webhooks').catch(() => []),
    api('/api/admin/webhooks/deliveries').catch(() => ({ stats: { pending: 0, delivered: 0, deadLetter: 0 }, deliveries: [] })),
    api('/api/admin/adapters/catalog').catch(() => ({ templates: [] })),
    api('/api/admin/adapters').catch(() => ({ adapters: [] })),
  ]);
  state.overview = overview;
  state.trackers = overview.trackers || [];
  state.autoTest = overview.autoTest || null;
  state.apiKeys = apiKeys || [];
  state.logs = logs || [];
  state.historyEvents = (changes.events || []).slice().reverse();
  state.historyNextCursor = changes.nextCursor ?? 0;
  state.recentReleases = recent.releases || [];
  state.webhooks = webhooks || [];
  state.webhookOutbox = deliveriesRes.stats || overview.webhookOutbox || { pending: 0, delivered: 0, deadLetter: 0 };
  state.webhookDeliveries = deliveriesRes.deliveries || [];
  state.catalogTemplates = catalog.templates || [];
  state.declarativeAdapters = adapters.adapters || [];
  $('#app-version').textContent = `v${overview.version}`;
  populateTrackerFilter();
  renderSecurityBanner(overview.security);
  renderAutoTest();
  renderTrackers();
  renderAdapters();
  renderHistory();
  renderClients();
  renderSystem(overview, state.logs);
}

function renderAdapters() {
  const catEl = $('#adapter-catalog-btns');
  if (catEl) {
    catEl.innerHTML = state.catalogTemplates.map((tpl) =>
      `<button type="button" class="btn btn-ghost btn-sm" data-tpl-id="${esc(tpl.id)}">+ ${esc(tpl.name)}</button>`
    ).join('');
    $$('[data-tpl-id]').forEach((b) => {
      b.onclick = () => {
        const found = state.catalogTemplates.find((x) => x.id === b.dataset.tplId);
        if (found) $('#adapter-yaml').value = found.yaml;
      };
    });
  }
  const instEl = $('#installed-adapters-list');
  if (instEl) {
    instEl.innerHTML = state.declarativeAdapters.map((a) => `
      <span class="badge accent">
        #${a.id} ${esc(a.slug)}
        <button type="button" class="btn btn-ghost btn-sm" data-del-adapter="${esc(a.slug)}" aria-label="Delete">✕</button>
      </span>
    `).join('');
    $$('[data-del-adapter]').forEach((b) => {
      b.onclick = async () => {
        await api(`/api/admin/adapters/${encodeURIComponent(b.dataset.delAdapter)}`, { method: 'DELETE' });
        await loadAll();
      };
    });
  }
}

function renderHistory() {
  const feedEl = $('#feed-status-text');
  if (feedEl && state.overview?.feed) {
    const f = state.overview.feed;
    const baseLine = f.enabled
      ? t('feed.statusLine', {
          sec: f.intervalSecs,
          runs: f.runsTotal,
          count: f.lastFetchedReleases,
          ok: f.lastTrackersOk,
          total: f.lastTrackersTotal,
        })
      : t('feed.disabled');
    feedEl.textContent = f.lastError ? `${baseLine} · ⚠ ${f.lastError}` : baseLine;
  }

  const outboxStatsEl = $('#webhooks-outbox-stats');
  if (outboxStatsEl) {
    const ob = state.webhookOutbox || { pending: 0, delivered: 0, deadLetter: 0 };
    outboxStatsEl.textContent = `${ob.pending ?? 0} pending · ${ob.delivered ?? 0} delivered · ${ob.deadLetter ?? 0} dead`;
  }
  const delivEl = $('#webhooks-deliveries-list');
  if (delivEl) {
    delivEl.innerHTML = state.webhookDeliveries.length
      ? state.webhookDeliveries.slice(0, 15).map((d) => {
          const cls = d.status === 'delivered' ? 'ok' : d.status === 'dead_letter' ? 'err' : 'warn';
          return `
            <div class="release-card">
              <div class="release-main">
                <div class="release-chips">
                  <span class="badge ${cls}">${esc(d.status)}</span>
                  <span class="badge muted-badge">#${d.id} · ${esc(d.eventType)}</span>
                  <span class="badge muted-badge">${d.attempts}/${d.maxAttempts}</span>
                  ${d.lastStatusCode ? `<span class="badge info">HTTP ${d.lastStatusCode}</span>` : ''}
                </div>
                ${d.lastError ? `<div class="release-meta error mt-6">${esc(d.lastError)}</div>` : ''}
              </div>
              <div class="release-actions">
                ${d.status !== 'delivered' ? `<button class="btn btn-secondary btn-sm" data-retry-deliv="${d.id}" type="button">${esc(t('webhooks.retry'))}</button>` : ''}
              </div>
            </div>`;
        }).join('')
      : '';
    $$('[data-retry-deliv]').forEach((b) => {
      b.onclick = async () => {
        const id = Number(b.dataset.retryDeliv);
        b.disabled = true;
        try {
          await api(`/api/admin/webhooks/deliveries/${id}/retry`, { method: 'POST' });
          toast(t('webhooks.requeued', { id }));
          await loadAll();
        } catch (err) {
          toast(err.message);
        } finally {
          b.disabled = false;
        }
      };
    });
  }

  const whEl = $('#webhooks-list');
  if (whEl) {
    whEl.innerHTML = state.webhooks.length
      ? state.webhooks.map((w) => `
          <div class="release-card">
            <div class="release-main">
              <div class="release-title">${esc(w.name)}</div>
              <div class="release-meta">
                <code>${esc(w.url)}</code>
                ${w.queryFilter ? `<span class="badge info">${esc(w.queryFilter)}</span>` : ''}
                ${w.hasSecret ? '<span class="badge ok">HMAC</span>' : ''}
                ${w.lastStatus ? `<span class="badge ${w.lastStatus.startsWith('ok:') ? 'ok' : 'err'}">${esc(w.lastStatus)}</span>` : ''}
              </div>
            </div>
            <div class="release-actions">
              <button class="btn btn-secondary btn-sm" data-test-wh="${esc(w.id)}" type="button">${t('actions.test')}</button>
              <button class="btn btn-danger btn-sm" data-del-wh="${esc(w.id)}" type="button">${t('actions.delete')}</button>
            </div>
          </div>`).join('')
      : `<div class="empty-state">${esc(t('webhooks.empty'))}</div>`;

    $$('[data-test-wh]').forEach((b) => {
      b.onclick = async () => {
        b.disabled = true;
        try {
          const res = await api(`/api/admin/webhooks/${encodeURIComponent(b.dataset.testWh)}/test`, { method: 'POST' });
          toast(t('webhooks.testOk', { code: res.status }));
          await loadAll();
        } catch (err) {
          toast(err.message);
        } finally {
          b.disabled = false;
        }
      };
    });
    $$('[data-del-wh]').forEach((b) => {
      b.onclick = async () => {
        await api(`/api/admin/webhooks/${encodeURIComponent(b.dataset.delWh)}`, { method: 'DELETE' });
        toast(t('webhooks.deleted'));
        await loadAll();
      };
    });
  }

  const curEl = $('#history-cursor-badge');
  if (curEl) curEl.textContent = `cursor: ${state.historyNextCursor}`;
  const cntEl = $('#history-recent-count');
  if (cntEl) cntEl.textContent = String(state.recentReleases.length);
  const locale = lang === 'ru' ? 'ru-RU' : 'en-US';

  const evList = $('#history-events-list');
  if (evList) {
    evList.innerHTML = state.historyEvents.length
      ? state.historyEvents.map((ev) => {
          const badgeCls = ev.eventType === 'release.episodes_added'
            ? 'ok'
            : ev.eventType === 'release.infohash_changed'
              ? 'warn'
              : 'info';
          return `
            <div class="release-card">
              <div class="release-main">
                <div class="release-chips">
                  <span class="badge ${badgeCls}">${esc(ev.eventType)}</span>
                  <span class="badge muted-badge">#${ev.cursor}</span>
                  ${ev.episodesLabel ? `<span class="badge ok">${esc(ev.episodesLabel)}</span>` : ''}
                </div>
                <div class="release-title mt-6">${esc(ev.title)}</div>
                <div class="release-meta">
                  <span>${esc(ev.indexer)}</span>
                  <span>${fmtBytes(ev.size)}</span>
                  <span>${new Date(ev.createdAt).toLocaleString(locale)}</span>
                </div>
              </div>
            </div>`;
        }).join('')
      : `<div class="empty-state">${esc(t('history.emptyEvents'))}</div>`;
  }

  const recList = $('#history-recent-list');
  if (recList) {
    recList.innerHTML = state.recentReleases.length
      ? state.recentReleases.map((r) => `
          <div class="release-card">
            <div class="release-main">
              <div class="release-title">${esc(r.title)}</div>
              <div class="release-meta">
                <span>${esc(r.indexer)}</span>
                <span>${fmtBytes(r.size)}</span>
                <span>${t('search.seeders')}: ${r.seeders ?? 0}</span>
                <code>${esc(r.releaseId)}</code>
              </div>
            </div>
            <div class="release-actions">
              ${r.magnetUrl ? `<a class="btn btn-primary btn-sm" href="${esc(r.magnetUrl)}">Magnet</a>` : ''}
              ${r.infoUrl ? `<a class="btn btn-ghost btn-sm" href="${esc(r.infoUrl)}" target="_blank" rel="noreferrer">${t('actions.topic')}</a>` : ''}
            </div>
          </div>`).join('')
      : `<div class="empty-state">${esc(t('history.emptyRecent'))}</div>`;
  }
}

function populateTrackerFilter() {
  const sel = $('#f-tracker');
  const current = sel.value;
  sel.innerHTML = `<option value="">${esc(t('filters.allTrackers'))}</option>` +
    state.trackers.map((tr) => `<option value="${esc(tr.slug)}">#${tr.id} ${esc(tr.name)}${tr.enabled ? '' : ` (${t('trackers.disabled')})`}</option>`).join('');
  sel.value = current;
}

function renderSecurityBanner(sec) {
  const banner = $('#security-banner');
  if (!sec || sec.grade !== 'risk') {
    banner.classList.add('hidden');
    return;
  }
  $('#security-banner-text').textContent = t('security.bannerRisk');
  banner.classList.remove('hidden');
}

const ATTENTION_STATES = new Set([
  'authentication_required',
  'session_expired',
  'captcha_required',
  'challenge_required',
  'rate_limited',
]);

function renderAutoTest() {
  const at = state.autoTest;
  if (!at) return;
  const cfg = at.config || {};
  const total = (at.lastPassed || 0) + (at.lastFailed || 0);
  const lineEl = $('#autotest-status-line');
  if (lineEl) {
    const locale = lang === 'ru' ? 'ru-RU' : 'en-US';
    let text = cfg.enabled
      ? t('autotest.statusOn', {
          min: cfg.intervalMins ?? 30,
          mode: cfg.mode || 'search',
          runs: at.runsTotal ?? 0,
          ok: at.lastPassed ?? 0,
          total,
          ms: at.lastDurationMs ?? 0,
        })
      : t('autotest.statusOff', { runs: at.runsTotal ?? 0 });
    if (at.nextRunAt && cfg.enabled) {
      text += ` · next: ${new Date(at.nextRunAt).toLocaleTimeString(locale)}`;
    }
    lineEl.textContent = text;
  }

  // Заполняем форму настроек (если форма сейчас не открыта для редактирования пользователем)
  const form = $('#autotest-form');
  if (form && form.classList.contains('hidden')) {
    if ($('#at-enabled')) $('#at-enabled').checked = Boolean(cfg.enabled);
    if ($('#at-include-disabled')) $('#at-include-disabled').checked = Boolean(cfg.includeDisabled);
    if ($('#at-auto-relogin')) $('#at-auto-relogin').checked = Boolean(cfg.autoReloginOnExpired);
    if ($('#at-interval')) $('#at-interval').value = cfg.intervalMins ?? 30;
    if ($('#at-mode')) $('#at-mode').value = cfg.mode || 'search';
    if ($('#at-query')) $('#at-query').value = cfg.testQuery || '2026';
    if ($('#at-autodisable')) $('#at-autodisable').value = cfg.autoDisableAfterFailures ?? 0;

    const picker = $('#at-trackers-picker');
    if (picker) {
      const selected = new Set(cfg.trackerIds || []);
      picker.innerHTML = state.trackers.map((tr) => `
        <label class="checkbox-inline">
          <input type="checkbox" class="at-tracker-cb" value="${tr.id}" ${selected.has(tr.id) ? 'checked' : ''} />
          <span>#${tr.id} ${esc(tr.name)}</span>
        </label>
      `).join('');
    }
  }

  const resStrip = $('#autotest-results-strip');
  if (resStrip) {
    const results = at.lastResults || [];
    resStrip.innerHTML = results.map((r) => {
      const cls = r.skipped ? 'warn' : r.ok ? 'ok' : (ATTENTION_STATES.has(r.accessState) ? 'warn' : 'err');
      const extra = r.skipped ? t('diag.skipped') : r.ok
        ? `${r.sampleCount ? `${r.sampleCount} · ` : ''}${r.latencyMs} ${t('sys.ms')}${r.viaGateway ? ' · GW' : ''}`
        : `${r.accessState}${r.httpStatus ? ` (${r.httpStatus})` : ''}${r.autoDisabled ? ' · OFF' : ''}`;
      return `<span class="badge ${cls}" title="${esc([diagnosticDetails(r), r.error || r.mirror].filter(Boolean).join(' · '))}">${esc(r.name)}: ${esc([extra, r.ok ? '' : diagnosticDetails(r)].filter(Boolean).join(' · '))}</span>`;
    }).join('');
  }

  const histStrip = $('#autotest-history-strip');
  if (histStrip) {
    const locale = lang === 'ru' ? 'ru-RU' : 'en-US';
    const hist = (at.history || []).slice(0, 6);
    histStrip.innerHTML = hist.map((h) => {
      const cls = h.failed === 0 ? 'ok' : (h.passed > 0 ? 'warn' : 'err');
      const tm = new Date(h.startedAt).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' });
      return `<span class="badge muted-badge">${esc(tm)} · <strong class="badge ${cls}">${h.passed}/${h.total}</strong> · ${h.durationMs}${t('sys.ms')}</span>`;
    }).join('');
  }
}

function renderTrackers() {
  const countEl = $('#trackers-count');
  if (countEl) countEl.textContent = String(state.trackers.length);

  let availableCount = 0;
  let attentionCount = 0;
  let unavailableCount = 0;
  let disabledCount = 0;

  state.trackers.forEach((tr) => {
    const st = tr.health?.status || 'unknown';
    const acc = tr.health?.access_state || 'unknown';
    if (!tr.enabled || st === 'disabled') {
      disabledCount += 1;
    } else if (st === 'ok' || acc === 'available') {
      availableCount += 1;
    } else if (ATTENTION_STATES.has(acc)) {
      attentionCount += 1;
    } else if (st === 'degraded' || st === 'circuit_open' || acc === 'access_denied' || acc === 'network_error') {
      unavailableCount += 1;
    } else {
      disabledCount += 1;
    }
  });

  const summaryEl = $('#tracker-health-summary');
  if (summaryEl) {
    summaryEl.innerHTML = `
      <div class="health-stat ok"><span class="health-stat-label">${esc(t('trackers.summaryAvailable'))}</span><span class="health-stat-val">${availableCount}</span></div>
      <div class="health-stat warn"><span class="health-stat-label">${esc(t('trackers.summaryAttention'))}</span><span class="health-stat-val">${attentionCount}</span></div>
      <div class="health-stat err"><span class="health-stat-label">${esc(t('trackers.summaryUnavailable'))}</span><span class="health-stat-val">${unavailableCount}</span></div>
      <div class="health-stat"><span class="health-stat-label">${esc(t('trackers.summaryDisabled'))}</span><span class="health-stat-val">${disabledCount}</span></div>
    `;
  }

  const grid = $('#trackers-grid');
  grid.innerHTML = state.trackers.map((tr) => {
    const h = tr.health || {};
    const st = h.status || 'unknown';
    const acc = h.access_state || 'unknown';
    const isAttention = tr.enabled && ATTENTION_STATES.has(acc);
    const cls = !tr.enabled
      ? 'muted-badge'
      : st === 'ok'
        ? 'ok'
        : isAttention
          ? 'warn'
          : st === 'degraded' || st === 'circuit_open'
            ? 'err'
            : 'muted-badge';

    let badgeText = !tr.enabled
      ? t('health.disabled')
      : acc !== 'unknown'
        ? t(`access.${acc}`)
        : t(`health.${st}`);
    if (tr.enabled && h.last_http_status && h.last_http_status >= 400 && !badgeText.includes(String(h.last_http_status))) {
      badgeText += ` (${h.last_http_status})`;
    }
    if (tr.enabled && h.retry_after_secs) {
      badgeText += ` · ${h.retry_after_secs}${t('sys.sec')}`;
    }

    const lastLat = h.last_latency_ms != null ? `${h.last_latency_ms} ${t('sys.ms')}` : '—';
    const avgLat = h.avg_latency_ms != null ? ` (${t('trackers.avgLatency')} ${h.avg_latency_ms} ${t('sys.ms')})` : '';
    const sessKey = h.session_status || (tr.has_cookie ? 'manual_cookie' : tr.has_session ? 'active' : 'none');
    const authText = tr.requires_auth
      ? t(`trackers.session.${sessKey}`)
      : (tr.has_cookie ? t('trackers.session.manual_cookie') : t('trackers.authPublic'));
    const tlsHint = tr.allow_insecure_tls ? ` · ${t('trackers.tlsDisabled')}` : '';

    const caps = tr.capabilities || {};
    const capPills = [];
    if (tr.gateway_status === 'allowed') capPills.push('<span class="badge info">' + esc(t('trackers.gatewayAllowed')) + '</span>');
    if (caps.encoding) capPills.push(`<span class="badge muted-badge">${esc(caps.encoding.toUpperCase())}</span>`);
    if (caps.supportsImdb) capPills.push('<span class="badge info">IMDb</span>');
    if (caps.declarative) capPills.push('<span class="badge accent">YAML</span>');

    const needsLogin = tr.requires_auth && !tr.has_cookie && !tr.has_session && !(tr.username && tr.has_password);
    const hintKey = needsLogin && acc === 'unknown' ? 'hint.authentication_required' : `hint.${acc}`;
    const hasHint = tr.enabled && Boolean(I18N[lang]?.[hintKey]);
    const hintCls = acc === 'access_denied' ? 'err' : 'warn';
    const showReset = tr.enabled && (st === 'circuit_open' || Boolean(h.retry_after_secs));

    return `
      <div class="card tracker-card${tr.enabled ? '' : ' is-disabled'}">
        <div class="tracker-head">
          <strong>#${tr.id} ${esc(tr.name)}</strong>
          <div class="tracker-head-right">
            <span class="badge ${cls}">${esc(badgeText)}</span>
            <label class="switch-wrap" title="${esc(t('trackers.toggleLabel', { name: tr.name }))}">
              <input
                type="checkbox"
                switch
                role="switch"
                class="tws-switch"
                data-toggle-tracker="${tr.id}"
                aria-label="${esc(t('trackers.toggleLabel', { name: tr.name }))}"
                ${tr.enabled ? 'checked' : ''}
              />
            </label>
          </div>
        </div>
        <div class="tracker-meta">
          <div>${t('trackers.status')}: <b>${tr.enabled ? t('trackers.enabled') : t('trackers.disabled')}</b> · ${t('trackers.auth')}: ${esc(authText)}</div>
          <div>${t('trackers.mirror')}: ${esc(tr.mirrors?.[0] || '—')} (${tr.mirrors?.length || 0})${tlsHint}</div>
          <div>${t('trackers.proxy')}: ${esc(tr.proxy_url || t('trackers.direct'))} · ${t('trackers.latency')}: ${lastLat}${avgLat}</div>
          ${capPills.length ? `<div class="tracker-caps">${capPills.join('')}</div>` : ''}
          ${trackerWarnings(tr).map((text) => '<div class="tracker-hint warn">' + esc(text) + '</div>').join('')}
          ${h.last_error ? `<div class="error">${esc(h.last_error)}</div>` : ''}
          ${hasHint ? `<div class="tracker-hint ${hintCls}">${esc(t(hintKey))}</div>` : ''}
        </div>
        <div class="tracker-actions">
          <button class="btn btn-secondary" data-edit="${tr.id}" type="button">${t('actions.configure')}</button>
          <button class="btn btn-secondary" data-test="${tr.id}" type="button">${t('actions.test')}</button>
          <button class="btn btn-ghost" data-diagnose="${tr.id}" type="button">${t('actions.diagnose')}</button>
          ${tr.requires_auth ? `<button class="btn btn-ghost" data-relogin="${tr.id}" type="button">${t('actions.relogin')}</button>` : ''}
          ${showReset ? `<button class="btn btn-ghost" data-reset-tracker="${tr.id}" type="button">${t('actions.resetCooldown')}</button>` : ''}
        </div>
      </div>`;
  }).join('');

  $$('[data-toggle-tracker]').forEach((cb) => cb.onchange = () => toggleTrackerEnabled(Number(cb.dataset.toggleTracker), cb));
  $$('[data-edit]').forEach((b) => b.onclick = () => openEditModal(Number(b.dataset.edit)));
  $$('[data-test]').forEach((b) => b.onclick = () => testTracker(Number(b.dataset.test), b));
  $$('[data-diagnose]').forEach((b) => b.onclick = () => diagnoseTracker(Number(b.dataset.diagnose), b));
  $$('[data-relogin]').forEach((b) => b.onclick = () => reloginTracker(Number(b.dataset.relogin), b));
  $$('[data-reset-tracker]').forEach((b) => b.onclick = () => resetTrackerCooldown(Number(b.dataset.resetTracker), b));
}

async function diagnoseTracker(id, btn) {
  btn.disabled = true;
  const orig = btn.textContent;
  btn.textContent = t('diag.running');
  try {
    const rep = await api(`/api/admin/trackers/${id}/diagnose`, { method: 'POST' });
    $('#diag-modal-title').textContent = `${t('diag.title')} · ${rep.name}`;
    $('#diag-modal-body').innerHTML = (rep.mirrors || []).map((m) => `
      <div class="card">
        <div class="tracker-head">
          <strong>${esc(m.mirror)}</strong>
          <span class="badge ${(m.searchAccessState || m.accessState) === 'available' ? 'ok' : 'warn'}">${esc(m.searchAccessState || m.accessState)}${(m.searchAccessState ? m.searchHttpStatus : m.httpStatus) ? ` (${m.searchAccessState ? m.searchHttpStatus : m.httpStatus})` : ''}</span>
        </div>
        <div class="tracker-meta mt-6">
          <div>${t('diag.home')}: ${esc(m.accessState)} ${m.httpStatus || ''} · ${t('trackers.latency')}: ${m.latencyMs} ${t('sys.ms')} · ${fmtBytes(m.bodyBytes)}${m.bodyTruncated ? ' (prefix)' : ''}${m.serverHeader ? ` · Server: ${esc(m.serverHeader)}` : ''}${m.cfRay ? ` · CF-Ray: ${esc(m.cfRay)}` : ''}</div>
          ${m.searchAccessState ? `<div>${t('diag.probe')}: <strong>${esc(m.searchAccessState)}</strong>${m.searchHttpStatus ? ` (${m.searchHttpStatus})` : ''}${m.searchLatencyMs != null ? ` · ${m.searchLatencyMs} ${t('sys.ms')}` : ''}${m.searchError ? ` — ${esc(m.searchError)}` : ''}</div>` : ''}
          ${(m.gatewayTested || m.gatewayError) ? `<div>External Gateway: <strong>${esc(m.gatewayAccessState || 'error')}</strong>${m.gatewayHttpStatus ? ` (${m.gatewayHttpStatus})` : ''}${m.gatewayLatencyMs != null ? ` · ${m.gatewayLatencyMs} ${t('sys.ms')}` : ''}${m.gatewayError ? ` — ${esc(m.gatewayError)}` : ''}</div>` : ''}
          ${m.error ? `<div class="error">${esc(m.error)}</div>` : ''}
          <div class="tracker-hint">${esc(m.recommendation)}</div>
        </div>
      </div>
    `).join('');
    $('#diagnose-modal').showModal();
  } catch (e) {
    toast(e.message);
  } finally {
    btn.disabled = false;
    btn.textContent = orig;
  }
}

async function resetTrackerCooldown(id, btn) {
  const tr = state.trackers.find((x) => x.id === id);
  btn.disabled = true;
  try {
    await api(`/api/admin/trackers/${id}/reset`, { method: 'POST' });
    toast(t('toast.cooldownReset', { name: tr?.name || `#${id}` }));
    await loadAll();
  } catch (e) {
    toast(e.message);
  } finally {
    btn.disabled = false;
  }
}

async function toggleTrackerEnabled(id, checkbox) {
  const tr = state.trackers.find((x) => x.id === id);
  const nextEnabled = checkbox.checked;
  checkbox.disabled = true;
  try {
    await api(`/api/admin/trackers/${id}`, {
      method: 'PATCH',
      body: JSON.stringify({ enabled: nextEnabled }),
    });
    toast(t(nextEnabled ? 'toast.trackerEnabled' : 'toast.trackerDisabled', { name: tr?.name || `#${id}` }));
    await loadAll();
  } catch (e) {
    checkbox.checked = !nextEnabled;
    toast(e.message);
  } finally {
    checkbox.disabled = false;
  }
}

function openEditModal(id) {
  const tr = state.trackers.find((x) => x.id === id);
  if (!tr) return;
  $('#modal-tracker-title').textContent = `${t('modal.title')} · ${tr.name}`;
  $('#edit-id').value = tr.id;
  $('#edit-enabled').checked = Boolean(tr.enabled);
  $('#edit-mirrors').value = (tr.mirrors || []).join('\n');
  $('#edit-proxy').value = tr.proxy_url || '';
  if ($('#edit-gateway')) $('#edit-gateway').value = tr.external_gateway_url || '';
  if ($('#edit-gateway-token')) $('#edit-gateway-token').value = '';
  $('#edit-insecure-tls').checked = Boolean(tr.allow_insecure_tls);
  $('#edit-timeout').value = tr.timeout_secs || 12;
  $('#edit-rpm').value = tr.rate_limit_per_min || 25;
  if ($('#edit-feed-interval')) $('#edit-feed-interval').value = tr.feed_interval_secs || 0;
  $('#edit-username').value = tr.username || '';
  $('#edit-password').value = '';
  $('#edit-cookie').value = '';
  if ($('#edit-clear-cookie')) $('#edit-clear-cookie').checked = false;
  $('#tracker-modal').showModal();
}

function trackerWarnings(tr) {
  const hints = [];
  if (tr.gateway_status === 'blocked') hints.push(t('trackers.gatewayBlocked'));
  if (tr.gateway_status === 'token_error') hints.push(t('trackers.gatewayTokenError'));
  if (tr.timeout_secs * 1000 > tr.search_deadline_ms) {
    hints.push(t('trackers.searchBudget', { total: tr.search_deadline_ms / 1000, request: tr.timeout_secs }));
  }
  if (tr.health?.last_http_status === 503 && tr.health.retry_after_secs && tr.health.access_state === 'network_error') {
    hints.push(t('trackers.temporaryFailure'));
  }
  return hints;
}

function diagnosticDetails(d) {
  if (!d || d.skipped) return '';
  const stage = d.failure_stage ?? d.failureStage;
  const parts = stage ? [t('diag.stage.' + stage)] : [];
  if (d.gateway_attempted ?? d.gatewayAttempted) {
    const ok = d.gateway_succeeded ?? d.gatewaySucceeded;
    const ms = d.gateway_latency_ms ?? d.gatewayLatencyMs;
    parts.push(t(ok ? 'diag.stage.gatewayOk' : 'diag.stage.gatewayFailed')
      + (ms == null ? '' : ' (' + ms + ' ' + t('sys.ms') + ')'));
  }
  return parts.join(' · ');
}

async function testTracker(id, btn) {
  btn.disabled = true;
  btn.textContent = t('actions.testing');
  try {
    const res = await api(`/api/admin/trackers/${id}/test`, { method: 'POST' });
    const message = res.ok
      ? t('toast.testOk', { count: res.sampleCount, ms: res.diagnostic?.latency_ms ?? 0 })
      : t('toast.testErr', { err: res.diagnostic?.error || 'fail' });
    toast([diagnosticDetails(res.diagnostic), message].filter(Boolean).join(' · '));
    await loadAll();
  } catch (e) {
    toast(t('toast.testErr', { err: e.message }));
  } finally {
    btn.disabled = false;
    btn.textContent = t('actions.test');
  }
}

async function reloginTracker(id, btn) {
  btn.disabled = true;
  try {
    const res = await api(`/api/admin/trackers/${id}/relogin`, { method: 'POST' });
    toast(res.ok ? t('toast.reloginOk', { mirror: res.mirror }) : res.error);
    await loadAll();
  } catch (e) {
    toast(e.message);
  } finally {
    btn.disabled = false;
  }
}

function renderClients() {
  const base = state.overview?.baseUrl || window.location.origin;
  const firstRevealed = state.apiKeys.map((k) => state.revealedKeys[k.id]).find(Boolean);
  const keyPlaceholder = firstRevealed || '<API_KEY>';
  $('#snippet-anisync').textContent = `TWS_URL=${base}\nTWS_API_KEY=${keyPlaceholder}\n# Drop-in Prowlarr fallback:\nPROWLARR_URL=${base}`;
  $('#snippet-native').textContent = `curl -H "X-Api-Key: ${keyPlaceholder}" \\\n  "${base}/api/tws/v1/search?q=Harry+Potter+2026&quality=2160p,1080p&audio=ru&dedupe=true&only_video=true"`;
  $('#snippet-torznab').textContent = `URL: ${base}/torznab/all/api\nAPI Key: ${keyPlaceholder}\n\n# Single tracker (RuTor #1):\n${base}/torznab/1/api`;
  const chEl = $('#snippet-changes');
  if (chEl) {
    chEl.textContent = `# Incremental Changes (AniSync):\nGET ${base}/api/tws/v1/changes?cursor=0&limit=100\n# SSE Streaming Search:\nGET ${base}/api/tws/v1/search/stream?q=Dune\n# RSS 2.0 Recent Feed:\nGET ${base}/api/tws/v1/rss?apikey=${keyPlaceholder}`;
  }
  const opsEl = $('#snippet-ops');
  if (opsEl) {
    opsEl.textContent = `# OpenAPI 3.1 Spec:\n${base}/api/tws/v1/openapi.json\n\n# Prometheus Metrics:\ncurl -H "X-Api-Key: ${keyPlaceholder}" "${base}/metrics"`;
  }
  const mcpEl = $('#snippet-mcp');
  if (mcpEl) {
    mcpEl.textContent = `POST ${base}/mcp\nX-Api-Key: ${keyPlaceholder}\nContent-Type: application/json\n\n{"jsonrpc":"2.0","id":1,"method":"tools/list"}`;
  }

  const locale = lang === 'ru' ? 'ru-RU' : 'en-US';
  $('#apikeys-list').innerHTML = state.apiKeys.map((k) => {
    const revealed = state.revealedKeys[k.id];
    const displayKey = revealed || k.maskedKey;
    const scopesHtml = (k.scopes || []).map((s) => `<span class="badge muted-badge">${esc(s)}</span>`).join('');
    const lastUsed = k.lastUsedAt ? new Date(k.lastUsedAt).toLocaleString(locale) : t('clients.neverUsed');
    return `
      <div class="release-card">
        <div class="release-main">
          <div class="release-title">${esc(k.name)}</div>
          <div class="release-chips">${scopesHtml}</div>
          <div class="release-meta">
            <code>${esc(displayKey)}</code>
            <span>${t('clients.created')}: ${new Date(k.createdAt).toLocaleString(locale)}</span>
            <span>${t('clients.lastUsed')}: ${lastUsed}</span>
          </div>
        </div>
        <div class="release-actions">
          <button class="btn btn-secondary btn-sm" data-reveal-key="${esc(k.id)}" type="button">${revealed ? t('actions.hide') : t('actions.reveal')}</button>
          ${revealed ? `<button class="btn btn-secondary btn-sm" data-copy-raw="${esc(revealed)}" type="button">${t('actions.copy')}</button>` : ''}
          <button class="btn btn-danger btn-sm" data-del-key="${esc(k.id)}" type="button">${t('actions.delete')}</button>
        </div>
      </div>`;
  }).join('');

  $$('[data-reveal-key]').forEach((b) => b.onclick = async () => {
    const id = b.dataset.revealKey;
    if (state.revealedKeys[id]) {
      delete state.revealedKeys[id];
      renderClients();
      return;
    }
    try {
      const res = await api(`/api/admin/api-keys/${id}/reveal`, { method: 'POST' });
      state.revealedKeys[id] = res.key;
      renderClients();
    } catch (e) {
      toast(e.message);
    }
  });
  $$('[data-copy-raw]').forEach((b) => b.onclick = () => {
    navigator.clipboard.writeText(b.dataset.copyRaw);
    toast(t('toast.copied'));
  });
  $$('[data-del-key]').forEach((b) => b.onclick = async () => {
    await api(`/api/admin/api-keys/${b.dataset.delKey}`, { method: 'DELETE' });
    delete state.revealedKeys[b.dataset.delKey];
    toast(t('toast.keyDeleted'));
    await loadAll();
  });
}

function renderSystem(overview, logs) {
  const enabledCount = state.trackers.filter((tr) => tr.enabled).length;
  const hist = overview.history || { trackedReleases: 0, totalEvents: 0 };
  $('#sys-stats').innerHTML = `
    <div class="card"><div class="muted">${t('sys.version')}</div><div class="stat-val">v${esc(overview.version)}</div></div>
    <div class="card"><div class="muted">${t('sys.trackers')}</div><div class="stat-val">${enabledCount} / ${state.trackers.length}</div></div>
    <div class="card"><div class="muted">${t('sys.cacheEntries')}</div><div class="stat-val">${overview.cacheEntries}</div></div>
    <div class="card"><div class="muted">${t('sys.cacheTtl')}</div><div class="stat-val">${overview.cacheTtlSecs} ${t('sys.sec')}</div></div>
    <div class="card"><div class="muted">${t('sys.historyReleases')}</div><div class="stat-val">${hist.trackedReleases ?? 0}</div></div>
    <div class="card"><div class="muted">${t('sys.historyEvents')}</div><div class="stat-val">${hist.totalEvents ?? 0}</div></div>
  `;

  const sec = overview.security || {};
  const gradeCls = sec.grade === 'good' ? 'ok' : sec.grade === 'warn' ? 'warn' : 'err';
  const warnings = sec.warnings || [];
  $('#security-posture').innerHTML = `
    <div class="posture-checks">
      <span class="badge ${gradeCls}">${t(`security.grade.${sec.grade || 'warn'}`)}</span>
      <span class="badge ok">✓ ${t('security.check.csrf')}</span>
      <span class="badge ok">✓ ${t('security.check.rateLimit')}</span>
      <span class="badge ok">✓ ${t('security.check.encrypted')}</span>
      <span class="badge ${sec.secureCookies ? 'ok' : 'warn'}">${sec.secureCookies ? '✓' : '!'} ${t('security.check.cookies')}</span>
      <span class="badge muted-badge">${t('security.check.sessions')}: ${sec.activeSessions ?? 1}</span>
    </div>
    <div class="posture-warnings">
      ${warnings.length
        ? warnings.map((w) => `<div class="warn-item ${esc(w.severity)}"><span>${esc(t(`security.warn.${w.code}`))}</span></div>`).join('')
        : `<div class="muted">${t('security.noWarnings')}</div>`}
    </div>
  `;

  const filter = $('#logs-filter')?.value || 'all';
  const filteredLogs = (logs || []).filter((l) => {
    if (filter === 'security') return l.target === 'security';
    if (filter === 'errors') return l.level === 'warn' || l.level === 'error';
    return true;
  });
  const locale = lang === 'ru' ? 'ru-RU' : 'en-US';
  $('#logs-list').innerHTML = filteredLogs.length
    ? filteredLogs.map((l) => {
      const lvlLabel = I18N[lang]?.[`logLevel.${l.level}`] || l.level;
      const targetLabel = I18N[lang]?.[`logTarget.${l.target}`] || l.target;
      const msgText = localizeLogMessage(l.message);
      return `
      <div class="log-row">
        <span class="muted">${new Date(l.timestamp).toLocaleTimeString(locale)}</span>
        <span class="badge ${l.level === 'error' ? 'err' : l.level === 'warn' ? 'warn' : 'ok'}">${esc(lvlLabel)}</span>
        <strong>${esc(targetLabel)}</strong>
        <span>${esc(msgText)}</span>
      </div>`;
    }).join('')
    : `<div class="empty-state">${t('logs.empty')}</div>`;
}

function localizeLogMessage(msg) {
  if (lang !== 'ru' || !msg) return msg;
  let m;
  if ((m = msg.match(/^OpenStream TWS v(.+) started$/))) return `Сервис OpenStream TWS v${m[1]} запущен`;
  if ((m = msg.match(/^Admin logged in from (.+)$/))) return `Вход администратора (${m[1]})`;
  if ((m = msg.match(/^Failed admin login attempt from (.+)$/))) return `Неудачная попытка входа администратора (${m[1]})`;
  if (msg === 'Admin logged out') return 'Выход администратора';
  if ((m = msg.match(/^Revoked all admin sessions \((\d+)\)$/))) return `Завершены все сессии администратора (${m[1]})`;
  if (msg === 'Search cache cleared manually' || msg === 'Search cache cleared by admin') return 'Кэш поиска очищен вручную';
  if (msg === 'Tracker settings updated') return 'Настройки трекера обновлены';
  if (msg === 'Tracker cooldown reset manually') return 'Пауза трекера сброшена вручную';
  if ((m = msg.match(/^Session expired — auto-relogin OK via (.+)$/))) return `Сессия истекла — авто-перелогин выполнен (${m[1]})`;
  if ((m = msg.match(/^API key created: (.+) \((.+)\)$/))) return `Создан API-ключ: ${m[1]} (${m[2]})`;
  if ((m = msg.match(/^API key revealed \(id=(.+)\)$/))) return `Раскрыт API-ключ (id=${m[1]})`;
  if ((m = msg.match(/^API key deleted \(id=(.+)\)$/))) return `Удалён API-ключ (id=${m[1]})`;
  if ((m = msg.match(/^Search failed \((\d+)ms\): (.+)$/))) return `Ошибка поиска (${m[1]} мс): ${m[2]}`;
  return msg;
}

function renderMetaChips(meta) {
  if (!meta) return '';
  const chips = [];
  if (meta.resolution) chips.push(`<span class="badge accent">${esc(meta.resolution)}</span>`);
  (meta.hdr || []).forEach((h) => chips.push(`<span class="badge warn">${esc(h)}</span>`));
  if (meta.source) chips.push(`<span class="badge info">${esc(meta.source)}</span>`);
  if (meta.codec) chips.push(`<span class="badge muted-badge">${esc(meta.codec)}</span>`);
  if (meta.season != null) {
    let epTxt = `${t('search.season')} ${meta.season}`;
    if (meta.episodes) {
      const range = meta.episodes.to ? `${meta.episodes.from}–${meta.episodes.to}` : `${meta.episodes.from}`;
      const tot = meta.episodes.total ? `/${meta.episodes.total}` : '';
      epTxt += ` · ${t('search.ep')} ${range}${tot}`;
    }
    chips.push(`<span class="badge ok">${esc(epTxt)}</span>`);
  }
  (meta.audioTypes || []).forEach((a) => chips.push(`<span class="badge muted-badge">${esc(a)}</span>`));
  (meta.audioCodecs || []).slice(0, 2).forEach((c) => chips.push(`<span class="badge muted-badge">${esc(c)}</span>`));
  if (meta.audioChannels) chips.push(`<span class="badge muted-badge">${esc(meta.audioChannels)}</span>`);
  (meta.studios || []).slice(0, 3).forEach((s) => chips.push(`<span class="badge info">${esc(s)}</span>`));
  if (meta.releaseGroup) chips.push(`<span class="badge muted-badge">${esc(meta.releaseGroup)}</span>`);
  if (meta.isProper) chips.push('<span class="badge warn">PROPER</span>');
  if (meta.isRepack) chips.push('<span class="badge warn">REPACK</span>');
  if (meta.hasSubtitles) chips.push(`<span class="badge muted-badge">${t('search.subtitles')}</span>`);
  if (meta.isUpdated) chips.push(`<span class="badge ok">${t('search.updated')}</span>`);
  return chips.length ? `<div class="release-chips">${chips.join('')}</div>` : '';
}

function renderSearchOutcome(outcome) {
  state.lastSearch = outcome;
  const diagHtml = (outcome.diagnostics || []).map((d) => `
    <span class="badge ${d.ok ? 'ok' : 'err'}" title="${esc(d.error || d.mirror || '')}">
      ${esc(d.name)}: ${diagnosticDetails(d) ? esc(diagnosticDetails(d)) + ' · ' : ''}${d.ok ? `${d.count} · ${d.latency_ms} ${t('sys.ms')}` : esc(d.error || 'err')}
    </span>
  `).join('');
  const partialBadge = outcome.partial
    ? `<span class="badge warn">${esc(t('search.partial'))}</span>`
    : '';
  $('#search-diag').innerHTML = `
    <span class="badge muted-badge">${outcome.fromCache ? t('search.fromCache') : t('search.live')} · ${outcome.latencyMs} ${t('sys.ms')} · ${t('search.shown')}: ${outcome.total} ${t('search.of')} ${outcome.totalBeforeFilter}</span>
    ${partialBadge}
    ${diagHtml}
  `;

  if (!outcome.releases?.length) {
    $('#search-results').innerHTML = `<div class="empty-state">${t('search.noResults')}</div>`;
    return;
  }

  $('#search-results').innerHTML = outcome.releases.map((r) => {
    const dupBadge = r.duplicateCount > 1
      ? `<span class="badge accent" title="${esc((r.altIndexers || []).join(', '))}">${esc(t('search.duplicates', { n: r.duplicateCount - 1 }))}</span>`
      : '';
    return `
    <div class="release-card">
      <div class="release-main">
        <div class="release-title">${esc(r.title)}</div>
        ${renderMetaChips(r.metadata)}
        <div class="release-meta">
          <span>${esc(r.indexer)}</span>
          ${dupBadge}
          <span>${fmtBytes(r.size)}</span>
          <span>${t('search.seeders')}: ${r.seeders ?? 0}</span>
        </div>
      </div>
      <div class="release-actions">
        ${r.magnetUrl ? `<a class="btn btn-primary btn-sm" href="${esc(r.magnetUrl)}">Magnet</a>` : ''}
        ${r.infoUrl ? `<a class="btn btn-ghost btn-sm" href="${esc(r.infoUrl)}" target="_blank" rel="noreferrer">${t('actions.topic')}</a>` : ''}
      </div>
    </div>`;
  }).join('');
}

// Event wiring
$$('.theme-btn').forEach((b) => {
  b.onclick = () => applyTheme(b.dataset.themeVal, true);
});

$$('.lang-btn').forEach((b) => {
  b.onclick = () => {
    lang = b.dataset.lang === 'en' ? 'en' : 'ru';
    localStorage.setItem('tws_lang', lang);
    applyI18n();
  };
});

document.addEventListener('click', (e) => {
  const link = e.target.closest?.('[data-nav]');
  if (!link) return;
  if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) {
    return;
  }
  e.preventDefault();
  switchTab(link.dataset.nav, { push: true });
});

$('#btn-reset-filters').onclick = () => {
  $('#f-quality').value = '';
  $('#f-hdr').value = '';
  $('#f-audio').value = '';
  $('#f-studio').value = '';
  $('#f-tracker').value = '';
  $('#f-sort').value = 'seeders';
  $('#f-min-seeders').value = '';
  $('#f-subtitles').checked = false;
  $('#f-only-video').checked = true;
  if ($('#f-dedupe')) $('#f-dedupe').checked = false;
  if ($('#search-q').value.trim() || $('#search-imdb').value.trim()) {
    executeSearch(true);
  }
};

$('#logs-filter').onchange = () => {
  if (state.overview) renderSystem(state.overview, state.logs);
};

$$('[data-copy-el]').forEach((b) => {
  b.onclick = () => {
    const el = document.getElementById(b.dataset.copyEl);
    if (el) {
      navigator.clipboard.writeText(el.textContent);
      toast(t('toast.copied'));
    }
  };
});

$('#login-form').onsubmit = async (e) => {
  e.preventDefault();
  $('#login-error').classList.add('hidden');
  try {
    const res = await api('/api/admin/login', {
      method: 'POST',
      body: JSON.stringify({
        username: $('#login-user').value,
        password: $('#login-pass').value,
      }),
    });
    state.csrfToken = res.csrfToken;
    showApp();
    await loadAll();
  } catch (err) {
    $('#login-error').textContent = err.message;
    $('#login-error').classList.remove('hidden');
  }
};

$('#btn-logout').onclick = async () => {
  await api('/api/admin/logout', { method: 'POST' }).catch(() => {});
  state.csrfToken = null;
  showLogin();
};

$('#btn-revoke-sessions').onclick = async () => {
  await api('/api/admin/sessions/revoke-all', { method: 'POST' });
  state.csrfToken = null;
  toast(t('toast.sessionsRevoked'));
  showLogin();
};

$('#btn-clear-cache').onclick = async () => {
  await api('/api/admin/cache/clear', { method: 'POST' });
  toast(t('toast.cacheCleared'));
  await loadAll();
};

$('#btn-refresh-trackers').onclick = () => loadAll();
$('#btn-refresh-logs').onclick = () => loadAll();
if ($('#btn-refresh-history')) $('#btn-refresh-history').onclick = () => loadAll();

async function runParserPreview(rawTitle) {
  const title = (rawTitle || '').trim();
  if (!title) return;
  try {
    const res = await api(`/api/tws/v1/parse?title=${encodeURIComponent(title)}`);
    const meta = res.metadata || {};
    $('#parser-norm-title').textContent = meta.normalizedTitle || title;
    const pct = Math.round((meta.confidence ?? 0) * 100);
    $('#parser-confidence').textContent = `${t('parser.confidence')}: ${pct}% · v${meta.parserVersion || '2.0'}`;
    $('#parser-chips').innerHTML = renderMetaChips(meta);
    $('#parser-json').textContent = JSON.stringify(meta, null, 2);
    $('#parser-result').classList.remove('hidden');
  } catch (err) {
    toast(err.message);
  }
}

if ($('#parser-form')) {
  $('#parser-form').onsubmit = async (e) => {
    e.preventDefault();
    await runParserPreview($('#parser-input').value);
  };
}
$$('.parser-sample-btn').forEach((btn) => {
  btn.onclick = () => {
    $('#parser-input').value = btn.dataset.sample || '';
    runParserPreview(btn.dataset.sample || '');
  };
});

async function executeSearch(syncUrl = true) {
  const q = $('#search-q').value.trim();
  const imdb = $('#search-imdb').value.trim();
  if (!q && !imdb) return;
  const btn = $('#btn-search');
  btn.disabled = true;
  btn.textContent = t('search.searching');
  try {
    const params = new URLSearchParams();
    if (q) params.set('q', q);
    if (imdb) params.set('imdb_id', imdb);
    if ($('#search-bypass').checked) params.set('bypass_cache', 'true');
    if ($('#f-quality').value) params.set('quality', $('#f-quality').value);
    if ($('#f-hdr').value) params.set('hdr', $('#f-hdr').value);
    if ($('#f-audio').value) params.set('audio', $('#f-audio').value);
    if ($('#f-studio').value.trim()) params.set('studio', $('#f-studio').value.trim());
    if ($('#f-tracker').value) params.set('trackers', $('#f-tracker').value);
    if ($('#f-sort').value && $('#f-sort').value !== 'seeders') params.set('sort', $('#f-sort').value);
    if ($('#f-min-seeders').value) params.set('min_seeders', $('#f-min-seeders').value);
    if ($('#f-subtitles').checked) params.set('subtitles', 'true');
    if (!$('#f-only-video').checked) params.set('only_video', 'false');
    if ($('#f-dedupe')?.checked) params.set('dedupe', 'true');

    if (syncUrl) {
      const qs = params.toString();
      const targetUrl = qs ? `/search?${qs}` : '/search';
      if (window.location.pathname + window.location.search !== targetUrl) {
        history.replaceState({ tab: 'search' }, '', targetUrl);
      }
    }

    const apiParams = new URLSearchParams(params);
    if ($('#f-only-video').checked) apiParams.set('only_video', 'true');
    if ($('#f-sort').value) apiParams.set('sort', $('#f-sort').value);
    const outcome = await api(`/api/admin/search?${apiParams.toString()}`);
    renderSearchOutcome(outcome);
  } catch (err) {
    toast(err.message);
  } finally {
    btn.disabled = false;
    btn.textContent = t('search.submit');
  }
}

function restoreSearchFromUrl(autoRun = false) {
  const sp = new URLSearchParams(window.location.search);
  const q = sp.get('q') || '';
  const imdb = sp.get('imdb_id') || '';
  $('#search-q').value = q;
  $('#search-imdb').value = imdb;
  $('#search-bypass').checked = sp.get('bypass_cache') === 'true';
  $('#f-quality').value = sp.get('quality') || '';
  $('#f-hdr').value = sp.get('hdr') || '';
  $('#f-audio').value = sp.get('audio') || '';
  $('#f-studio').value = sp.get('studio') || '';
  $('#f-tracker').value = sp.get('trackers') || '';
  $('#f-sort').value = sp.get('sort') || 'seeders';
  $('#f-min-seeders').value = sp.get('min_seeders') || '';
  $('#f-subtitles').checked = sp.get('subtitles') === 'true';
  $('#f-only-video').checked = sp.get('only_video') !== 'false';
  if ($('#f-dedupe')) $('#f-dedupe').checked = sp.get('dedupe') === 'true';
  if (autoRun && (q || imdb)) {
    executeSearch(false);
  }
}

$('#search-form').onsubmit = async (e) => {
  e.preventDefault();
  await executeSearch(true);
};

$('#tracker-form').onsubmit = async (e) => {
  e.preventDefault();
  const id = Number($('#edit-id').value);
  const mirrors = $('#edit-mirrors').value.split('\n').map((s) => s.trim()).filter(Boolean);
  const payload = {
    enabled: $('#edit-enabled').checked,
    mirrors,
    proxy_url: $('#edit-proxy').value.trim(),
    allow_insecure_tls: $('#edit-insecure-tls').checked,
    timeout_secs: Number($('#edit-timeout').value) || 12,
    rate_limit_per_min: Number($('#edit-rpm').value) || 25,
    feed_interval_secs: Number($('#edit-feed-interval')?.value || 0),
    username: $('#edit-username').value.trim(),
  };
  const gateway = $('#edit-gateway')?.value.trim();
  const originalGateway = state.trackers.find((tr) => tr.id === id)?.external_gateway_url || '';
  if (gateway != null && gateway !== originalGateway) payload.external_gateway_url = gateway;
  if ($('#edit-gateway-token')?.value.trim()) {
    payload.external_gateway_token = $('#edit-gateway-token').value.trim();
  }
  if ($('#edit-password').value) payload.password = $('#edit-password').value;
  if ($('#edit-clear-cookie')?.checked) {
    payload.clear_cookie = true;
  } else if ($('#edit-cookie').value.trim()) {
    payload.cookie = $('#edit-cookie').value.trim();
  }

  try {
    await api(`/api/admin/trackers/${id}`, {
      method: 'PATCH',
      body: JSON.stringify(payload),
    });
    $('#tracker-modal').close();
    toast(t('toast.trackerSaved'));
    await loadAll();
  } catch (err) {
    toast(err.message);
  }
};

$('#modal-close').onclick = () => $('#tracker-modal').close();
$('#btn-modal-cancel').onclick = () => $('#tracker-modal').close();
if ($('#diag-modal-close')) $('#diag-modal-close').onclick = () => $('#diagnose-modal').close();

if ($('#btn-toggle-autotest-cfg')) {
  $('#btn-toggle-autotest-cfg').onclick = () => {
    const form = $('#autotest-form');
    if (form) form.classList.toggle('hidden');
  };
}

if ($('#btn-run-autotest')) {
  $('#btn-run-autotest').onclick = async () => {
    const btn = $('#btn-run-autotest');
    btn.disabled = true;
    const orig = btn.textContent;
    btn.textContent = t('autotest.running');
    try {
      const res = await api('/api/admin/autotest/run', {
        method: 'POST',
        body: JSON.stringify({ ignoreCooldown: true }),
      });
      const total = (res.lastPassed || 0) + (res.lastFailed || 0);
      toast(t('autotest.done', { ok: res.lastPassed || 0, total, ms: res.lastDurationMs || 0 }));
      await loadAll();
    } catch (e) {
      toast(e.message);
    } finally {
      btn.disabled = false;
      btn.textContent = orig;
    }
  };
}

if ($('#autotest-form')) {
  $('#autotest-form').onsubmit = async (e) => {
    e.preventDefault();
    const trackerIds = $$('.at-tracker-cb').filter((c) => c.checked).map((c) => Number(c.value));
    try {
      await api('/api/admin/autotest', {
        method: 'PATCH',
        body: JSON.stringify({
          enabled: $('#at-enabled').checked,
          intervalMins: Number($('#at-interval').value) || 30,
          mode: $('#at-mode').value || 'search',
          testQuery: $('#at-query').value.trim() || '2026',
          includeDisabled: $('#at-include-disabled').checked,
          autoReloginOnExpired: $('#at-auto-relogin').checked,
          autoDisableAfterFailures: Number($('#at-autodisable').value) || 0,
          trackerIds,
        }),
      });
      $('#autotest-form').classList.add('hidden');
      toast(t('autotest.saved'));
      await loadAll();
    } catch (err) {
      toast(err.message);
    }
  };
}

if ($('#btn-run-feed')) {
  $('#btn-run-feed').onclick = async () => {
    const btn = $('#btn-run-feed');
    btn.disabled = true;
    btn.textContent = t('feed.running');
    try {
      await api('/api/admin/feed/run', { method: 'POST' });
      await loadAll();
    } catch (e) {
      toast(e.message);
    } finally {
      btn.disabled = false;
      btn.textContent = t('feed.runNow');
    }
  };
}

if ($('#webhook-form')) {
  $('#webhook-form').onsubmit = async (e) => {
    e.preventDefault();
    try {
      await api('/api/admin/webhooks', {
        method: 'POST',
        body: JSON.stringify({
          name: $('#wh-name').value.trim(),
          url: $('#wh-url').value.trim(),
          query_filter: $('#wh-filter').value.trim() || null,
          secret: $('#wh-secret').value || null,
        }),
      });
      $('#wh-name').value = '';
      $('#wh-url').value = '';
      $('#wh-filter').value = '';
      $('#wh-secret').value = '';
      toast(t('webhooks.created'));
      await loadAll();
    } catch (err) {
      toast(err.message);
    }
  };
}

if ($('#adapter-form')) {
  $('#adapter-form').onsubmit = async (e) => {
    e.preventDefault();
    const yaml = $('#adapter-yaml').value.trim();
    if (!yaml) return;
    try {
      const res = await api('/api/admin/adapters', {
        method: 'POST',
        body: JSON.stringify({ yaml }),
      });
      toast(t('adapters.saved', { slug: res.slug }));
      await loadAll();
    } catch (err) {
      toast(err.message);
    }
  };
}

if ($('#btn-reload-adapters')) {
  $('#btn-reload-adapters').onclick = async () => {
    try {
      const res = await api('/api/admin/adapters/reload', { method: 'POST' });
      toast(t('adapters.reloaded', { count: res.loadedCount }));
      await loadAll();
    } catch (err) {
      toast(err.message);
    }
  };
}

$('#apikey-form').onsubmit = async (e) => {
  e.preventDefault();
  const name = $('#apikey-name').value.trim();
  if (!name) return;
  const scopes = $$('.scope-cb').filter((c) => c.checked).map((c) => c.value);
  if (!scopes.length) return toast(t('toast.scopeRequired'));
  const res = await api('/api/admin/api-keys', {
    method: 'POST',
    body: JSON.stringify({ name, scopes }),
  });
  $('#apikey-name').value = '';
  $('#new-key-value').textContent = res.key;
  $('#new-key-banner').classList.remove('hidden');
  state.revealedKeys[res.record.id] = res.key;
  toast(t('toast.keyCreated'));
  await loadAll();
};

$('#btn-close-new-key').onclick = () => $('#new-key-banner').classList.add('hidden');
$('#btn-copy-new-key').onclick = () => {
  navigator.clipboard.writeText($('#new-key-value').textContent);
  toast(t('toast.copied'));
};

// Optional WebMCP integration (feature-detected, zero-overhead in standard browsers)
function registerWebMcpTools() {
  const ctx = navigator.modelContext;
  if (!ctx || typeof ctx.registerTool !== 'function') return;
  try {
    ctx.registerTool({
      name: 'tws_search',
      description: 'Search torrent releases in OpenStream TWS Admin UI',
      inputSchema: {
        type: 'object',
        properties: {
          q: { type: 'string' },
          quality: { type: 'string' },
          dedupe: { type: 'boolean' },
        },
        required: ['q'],
      },
      execute: async (args) => {
        const sp = new URLSearchParams();
        if (args.q) sp.set('q', args.q);
        if (args.quality) sp.set('quality', args.quality);
        if (args.dedupe) sp.set('dedupe', 'true');
        return api(`/api/admin/search?${sp.toString()}`);
      },
    });
    ctx.registerTool({
      name: 'tws_list_trackers',
      description: 'List OpenStream TWS trackers with live Adaptive Transport health',
      inputSchema: { type: 'object', properties: {} },
      execute: async () => api('/api/admin/trackers'),
    });
  } catch {
    // Ignore unsupported WebMCP browser implementations
  }
}

// Bootstrap
applyTheme(getStoredTheme(), false);
const initialTab = tabFromPath(window.location.pathname);
switchTab(initialTab, { push: false });
applyI18n();
registerWebMcpTools();
(async () => {
  try {
    const me = await api('/api/admin/me');
    state.csrfToken = me.csrfToken;
    showApp();
    await loadAll();
    if (currentTab === 'search') {
      restoreSearchFromUrl(true);
    }
  } catch {
    showLogin();
  }
})();
