# TASK-1: неинтерактивный CLI, токены из файлов и книги по тегам для boosty_downloader

## Цель

Доработать `boosty_downloader_cli` в репозитории `C:\Develop\boosty_downloader` (форк `ath31st/boosty_downloader`, ветка `master`, версия 0.22.1), чтобы его можно было запускать из MCP-сервера `media-aggregate` без интерактивного меню, с учётными данными, которые доставляет Passbolt (через sink в файлы), и с офлайн-сборкой книг по тегам:
- неинтерактивный режим скачивания: URL(ы), опции и токены задаются флагами; никаких вопросов `dialoguer`, стабильные коды выхода, машиночитаемая сводка (`--json`);
- авторизация из файлов: `--access-token-file`, `--refresh-token-file`, `--client-id-file` (значения не в argv, не в логах, не в stdout); обновлённые после refresh токены атомарно записываются обратно в те же файлы;
- `--config <PATH>` — путь к config.json на процесс;
- сохранение метаданных и текста поста при скачивании (теги, автор, структурированный контент) и два офлайн-режима для локальной библиотеки: `--list-tags` (JSON со всеми тегами) и `--make-book <TAG>` (сборка постов с этим тегом в книги FB2/EPUB — по авторам и названиям);
- существующий интерактивный режим без аргументов и GUI-крейт `src-tauri` не меняются.

### Контракт CLI
Бинарник `boosty_downloader_cli` (`core`, бинарь `boosty_downloader_cli`).

Режимы:
- без аргументов → существующее интерактивное меню (как сейчас);
- `-h` / `--help` → обновлённый help (разделы: интерактивный, неинтерактивное скачивание, теги/книги), stdout, exit 0;
- есть `--url`/`--urls-file` → неинтерактивное скачивание;
- `--list-tags` → запрос списка тегов локальной библиотеки (сеть не используется);
- `--make-book <TAG>` → сборка книги(г) по тегу из локальной библиотеки (сеть не используется);
- режимы взаимоисключающие: комбинация `--url/--urls-file` с `--list-tags` или `--make-book`, либо `--list-tags` с `--make-book` → exit 2.

Флаги скачивания (только длинные; поддержать `--flag value` и `--flag=value`; неизвестный флаг, позиционный аргумент, отсутствие значения → stderr + exit 2):

| Флаг | Значение | По умолчанию |
|---|---|---|
| `--url <URL>` | URL Boosty (blog / post / bundle); повторяемый; в одном значении допустимо несколько через запятую | — |
| `--urls-file <PATH>` | файл со ссылками (по одной в строке, пустые строки игнорируются — как `file_handler::read_links_from_file`); можно вместе с `--url` | — |
| `--offset-url <URL>` | offset-ссылка (как в меню); допустима только если всего ровно один URL, иначе exit 2 | нет |
| `--download-path <DIR>` | переопределить каталог библиотеки/загрузки на запуск (создать при отсутствии; в конфиг не записывать) | `config::get_download_path(&cfg)` |
| `--posts-limit <N>` | переопределить `posts_limit` на запуск (N ≥ 1; в конфиг не записывать) | значение из конфига |
| `--comments <on\|off>` | переопределить `comments.enabled` на запуск | значение из конфига |
| `--download-options <LIST>` | через запятую из `video,audio,images,texts,files`; пусто/неизвестный токен → exit 2 | все пять |
| `--video-quality <Q>` | `ultra_hd\|full_hd\|high\|medium\|low` | `ultra_hd` |
| `--access-token-file <PATH>` | файл с access token | — |
| `--refresh-token-file <PATH>` | файл с refresh token | — |
| `--client-id-file <PATH>` | файл с client id (device id) | — |
| `--config <PATH>` | путь к config.json на процесс (для любого режима; при отсутствии файла создаётся дефолтный конфиг по этому пути; миграция legacy-конфига — только для пути по умолчанию) | существующий путь в `~/.config`/`%APPDATA%` |
| `--json` | неинтерактивное скачивание: stdout — ровно одна строка JSON-сводки; `--make-book`: сводка книг JSON-строкой в stdout | выкл |

Флаги режима книг/тегов:
| Флаг | Значение | По умолчанию |
|---|---|---|
| `--list-tags` | вывести все теги библиотеки (JSON в stdout, см. ниже) | — |
| `--make-book <TAG>` | собрать книгу из постов библиотеки с этим тегом | — |
| `--blog <BLOG>` | фильтр по блогу (для `--list-tags` и `--make-book`) | все блоги |
| `--book-format <LIST>` | `fb2`, `epub` или через запятую (напр. `fb2,epub`); только с `--make-book` | `fb2` |
| `--book-title <TITLE>` | заголовок книги; подстановки `{tag}`, `{author}`, `{blog}`; только с `--make-book` | тег в исходном написании |
| `--book-dir <DIR>` | каталог готовых книг; только с `--make-book` | `<download_path>/books` |

`--download-path` и `--config` допустимы во всех режимах (нужны, чтобы указать библиотеку). `--book-format/--book-title/--book-dir` вне `--make-book` → exit 2. В режимах `--list-tags`/`--make-book` токены и сеть не нужны: API-клиент не создаётся, `check_api` не вызывается.

Валидация и порядок (preflight — до любых сетевых вызовов) для скачивания: разобрать и провалидировать флаги → прочитать файлы токенов (не существуют/не читаются/пусты после trim → exit 2, в сообщении только путь, без содержимого) → загрузить конфиг → распарсить все URL и проверить offset-правило (`build_url_context`) → только потом создавать API-клиент/ходить в сеть. Ошибки preflight/usage → stderr (для `--json` stdout пуст в режиме скачивания), exit 2. Ошибки выполнения (сеть/API/скачивание/сборка) → exit 1.

Правила токенов (режим скачивания):
- Содержимое файла: UTF-8, trim пробелов и переводов строк; пустое → ошибка preflight.
- `--refresh-token-file` и `--client-id-file` задаются только парой (один без другого → exit 2).
- Приоритет над конфигом: значения из флагов-файлов перекрывают `access_token`/`refresh_token`/`device_id` из config.json в памяти; остальные настройки (posts_limit, comments, download_path) — из конфига и run-флагов.
- Применение auth как в `sync_auth`: если refresh+device_id заданы и access пуст → refresh через API; если access задан → использовать без refresh; если ничего не задано → как раньше. После refresh новые `access_token`/`refresh_token`:
  - если соответствующий `--*-file` задан — атомарно записать новое значение в этот файл (временный файл в том же каталоге + rename; на POSIX права 0600; без перевода строки); в config.json эти значения не писать;
  - если токены пришли из конфига (флагов-файлов не было) — прежнее поведение (сохранение в config.json);
  - если refresh выполнен, а `--access-token-file` не задан — новый access token используется в памяти, в лог пишется предупреждение, что он не сохранён.
- Значения токенов (и маскированные строки `cli::access_token_set`-вида) не выводятся в неинтерактивных режимах никуда: ни stdout, ни stderr, ни JSON, ни ошибки; client id тоже не печатать. В argv секреты не принимаются (никаких `--access-token`, `--password`).

Вывод неинтерактивного скачивания:
- Логи и прогресс — в stderr, plain text без ANSI; прогресс-строки не чаще ~1 раза в секунду (новый простой логгер `impl Logger` вместо `ConsoleLogger`/indicatif).
- `--json`: stdout — ровно одна строка: `{"ok": bool, "download_path": "<абсолютный путь>", "results": [{"url": "...", "ok": true, "pages": N}, {"url": "...", "ok": false, "error": "..."}]}` (у неуспешного — `url`, `ok`, `error`). Сводка печатается и при частичных ошибках (`ok: false`).
- URL обрабатываются последовательно; ошибка по одному URL логируется, остальные обрабатываются; exit 0 — все успешны, exit 1 — хотя бы один неуспешен.

### Теги и книги

**Сохранение при скачивании (и при обновлении уже скачанных постов):**
- В `post_handler::process` после сборки `PostPage` сохранять структурированный пост в `<post_folder>/post.json` (UTF-8 JSON): `post_id`, `title`, `created_at`, `author`, `blog`, `tags: string[]`, `body: Block[]` (плоский список блоков как в `PostPage`), `comments`. Для этого `Block`, `TextStyle`, `CommentView` (и `PostPage`/промежуточная структура) получают `Serialize`/`Deserialize`; путь к папке в JSON не хранить. HTML `index.html` и ассеты — как раньше.
- В `blog_index::PostRecord` добавить `#[serde(default)] tags: Vec<String>` и `#[serde(default)] author: String`; `upsert_post` (и вызовы в `post_handler`, `downloaded::refresh_blog`) заполняют их из `post.tags[].title` и `post.user.name`. Старые sidecar-файлы читаются (пустые поля).
- `post.json` пишется также при повторном скачивании поста через обновление библиотеки (`downloaded::download_posts` → `process_boosty_url` → `post_handler::process`). Посты, скачанные старой версией (без `post.json`/без тегов в sidecar), в книги не попадают до перезакачки/обновления — при сборке логируется предупреждение с их количеством.

**Библиотека и сопоставление тегов:**
- Источник книг/тегов — только `<download_path>` (без сети и токенов). Пост = папка с `post.json`; дополнительные метаданные можно брать из `<blog>/.boosty.json`.
- Тег сравнивается после trim и приведения к нижнему регистру (Unicode `to_lowercase`); отображаемое написание — из первого по хронологии подходящего поста.
- Посты книги сортируются по `created_at` по возрастанию (при равенстве — по `post_id`).

**`--list-tags`:** печатает в stdout ровно одну JSON-строку:
```json
{"ok": true, "download_path": "/abs/path", "tags": [{"tag": "Название", "posts": 3, "blogs": ["author"]}]}
```
`tags` — по одному объекту на тег, сортировка по `tag` без учёта регистра; `posts` — число постов с тегом (с учётом `--blog`), `blogs` — отсортированный список блогов. Логи — в stderr. Нет библиотеки/каталога → `{"ok": true, "download_path": "...", "tags": []}`, exit 0. Нет постов ни с одним тегом → пустой список. `--blog` ограничивает выборку.

**`--make-book <TAG>`:** собирает книги по постам с тегом из локальной библиотеки:
- Для каждого блога (отдельного автора), в котором есть посты с этим тегом, — отдельная книга (если задан `--blog` — только этот блог). Посты одного блога объединяются в один файл на каждый формат из `--book-format`.
- Автор книги: уникальные непустые `author` включённых постов через `", "` (в порядке постов); если пусто — имя блога. Заголовок: `--book-title` (с подстановкой `{tag}` = тег в исходном написании, `{author}`, `{blog}`) или тег в исходном написании. Язык `ru`.
- Имя файла: `<author> - <title>.<ext>`, санитизация как у `file_handler` (запрещённые символы `<>:"/\|?*` и управляющие → `_`, схлопнуть пробелы, длина ≤ 120, пустое → `book`); расширения `.fb2`, `.epub`; каталог `--book-dir` или `<download_path>/books` (создать). Существующие файлы книг перезаписываются.
- Текстовые блоки поста → глава/секция с заголовком поста: `Text` (обычный/`strong`/`em`), `ParagraphBreak` → новый абзац, `Link` → гиперссылка `text → url`, `List` (ordered → нумерованный/маркированный, вложенные элементы упрощённо), `Image`/`Smile` → текстовая пометка `[изображение: alt]` / alt, `VideoFile`/`Audio`/`FileLink` → абзац `[файл: title (rel)]` (для FileLink можно ссылкой), `Embed` → `[видео: watch_url]` (если `watch_url` пуст — `[встраиваемый блок]`). Комментарии в книгу не включаются.
- **FB2**: корректный XML `FictionBook` (namespace `http://www.gribuser.ru/xml/fictionbook/2.0`, `xmlns:l="http://www.w3.org/1999/xlink"`), `<description><title-info>` с `genre` (`prose`), `author` (`<nickname>автор</nickname>`), `book-title`, `lang ru`; `document-info` с `program-used boosty_downloader`, датой и id; `<body><title>` + `<section>` на пост (`<title><p>заголовок поста</p></title>`, абзацы `<p>`, `<strong>`, `<emphasis>`, ссылки `<a l:href="...">`); XML-экранирование всех текстов.
- **EPUB**: валидный ZIP-контейнер EPUB 3: первой записью без сжатия `mimetype` = `application/epub+zip`, `META-INF/container.xml` → `OEBPS/content.opf`, `OEBPS/nav.xhtml`, отдельный xhtml на пост (`OEBPS/text/post-XXX.xhtml`: заголовок `<h1>`/`<h2>`, `<p>`, `<strong>`, `<em>`, `<a href>`, `<ul>/<ol>/<li>`), UTF-8, XML-экранирование; в OPF — `dc:title`, `dc:creator`, `dc:language` = `ru`, `dc:identifier`, manifest/spine/nav. Допускается добавить крейт `zip` для упаковки/чтения EPUB (тестами).
- Нет подходящих постов (или только посты без `post.json`) → stderr-ошибка `No posts with tag '<tag>' ...`, exit 1, файлы не создаются. Часть постов блога пропущена (нет `post.json`) → предупреждение в stderr, книга собирается из доступных.
- Вывод `--make-book`: логи в stderr; с `--json` — одна JSON-строка в stdout:
```json
{"ok": true, "download_path": "/abs", "books": [{"tag": "Тег", "blog": "author", "title": "Тег", "author": "Автор", "posts": 5, "files": ["/abs/books/Автор - Тег.fb2"]}]}
```
без `--json` — человекочитаемые строки в stdout вида `book: <path> (<N> posts)`; exit 0. Ошибки → exit 1 (или 2 для неверных аргументов).

### Реализация (ориентиры)
- Новый `core/src/cli_args.rs`: ручной разбор argv (без clap; допустимые варианты — свои `ParseOutcome`/структуры), валидация значений и комбинаций режимов, unit-тесты.
- Новый `core/src/non_interactive.rs`: прогон скачивания (`build_url_context` → `process_boosty_url` с выбранными `DownloadOptions`/`VideoQuality`), plain-логгер (`impl Logger`, stderr, троттлинг прогресса), JSON-сводка, коды выхода.
- `core/src/config.rs`: override пути конфига для `--config`; чтение/атомарная запись token-файлов; подготовка auth из переопределений (переиспользовать `sync_auth`/`refresh_tokens`, не ломая сигнатуры существующих публичных функций).
- Сохранение поста: `core/src/post_page.rs` (derive Serialize/Deserialize), `core/src/post_handler.rs` (запись `post.json`, передача author/tags в `upsert_post`), `core/src/blog_index.rs` (поля `tags`, `author`), `core/src/downloaded.rs` (обновление tags/author в `refresh_blog`).
- Библиотека/книги: новые `core/src/library.rs` (чтение `post.json`, сбор тегов, фильтр по блогу), `core/src/book.rs` (сборка FB2/EPUB, санитизация имён, JSON-сводка), при необходимости `core/src/tags.rs`; `core/Cargo.toml` — при использовании `zip`.
- `core/src/main.rs`: `--help` → help; `--list-tags`/`--make-book` → офлайн-режимы; `--url/--urls-file` → неинтерактивное скачивание; иначе — существующее меню. `core/src/lib.rs`, `core/src/cli.rs` (help) — обновить.
- `README.md`: разделы «Неинтерактивный режим (CLI)», «Токены из файлов (Passbolt sink)», «Теги и книги (FB2/EPUB)» с примерами.

## Файлы

- `core/src/cli_args.rs`, `core/src/non_interactive.rs` (новые)
- `core/src/library.rs`, `core/src/book.rs` (новые)
- `core/src/main.rs`, `core/src/lib.rs`, `core/src/cli.rs`, `core/src/config.rs`, `core/src/post_page.rs`, `core/src/post_handler.rs`, `core/src/blog_index.rs`, `core/src/downloaded.rs`
- `core/tests/cli_noninteractive.rs` (новый), тесты книг/тегов (unit в модулях или `core/tests/books.rs`)
- `core/Cargo.toml` (при добавлении `zip`)
- `README.md`

## Критерии приёмки

1. `cargo test -p boosty_downloader_core` и `cargo build -p boosty_downloader_core --bin boosty_downloader_cli` проходят (нужен Rust stable; GUI `src-tauri` не собирается). Тесты покрывают:
   - парсер: `--flag value` и `--flag=value`, повторяемый `--url` и список через запятую, значения по умолчанию (все `download-options`, `ultra_hd`), ошибки exit 2 на неизвестный флаг / позиционный аргумент / пропущенное значение / неверные `download-options`, `video-quality`, `posts-limit` (0, отрицательное, не число), `--comments` не on/off; пустые аргументы → интерактивный режим; `--refresh-token-file` без `--client-id-file` и наоборот → exit 2; `--offset-url` при >1 URL → exit 2; взаимоисключающие режимы → exit 2; `--book-format/--book-title/--book-dir` без `--make-book` → exit 2;
   - `--help` (запуск бинарника): exit 0, stdout содержит `--url`, `--urls-file`, `--offset-url`, `--download-path`, `--posts-limit`, `--comments`, `--download-options`, `--video-quality`, `--access-token-file`, `--refresh-token-file`, `--client-id-file`, `--config`, `--json`, `--list-tags`, `--make-book`, `--blog`, `--book-format`, `--book-title`, `--book-dir`;
   - запуск бинарника с `--bogus` → exit 2, непустой stderr; с `--config <tmp>/config.json` и `--url https://example.com/x` → exit 2, без сетевых вызовов;
   - отсутствующий/пустой файл токена → exit 2, в stderr путь и нет содержимого других файлов; при `--refresh-token-file <файл с FAKE_REFRESH_SECRET>` + отсутствующем `--client-id-file` значение токена не попадает в stderr;
   - загрузка/сохранение конфига по `--config <tmp>`; token-файлы: trim при чтении, атомарная запись без перевода строки, права 0600 на unix (`#[cfg(unix)]`), JSON-сводка без полей с токенами;
   - `PostRecord` с `tags`/`author` читает старые sidecar без этих полей; `post.json` для поста содержит title/author/blog/tags/body; `--list-tags`: JSON-строка `{"ok":true,"download_path":...,"tags":[...]}` по фикстуре библиотеки (несколько блогов/постов, повторяющиеся теги, разный регистр), сортировка, `posts`/`blogs`, фильтр `--blog`, пустая библиотека → `tags: []`, exit 0; сеть не нужна (запуск офлайн);
   - `--make-book`: по фикстуре с `post.json` (тексты, strong/em, ссылки, списки, image/файл-блоки) тег собирается в книгу: FB2 — well-formed XML с `<FictionBook>`, `title-info` (author/title/lang), секции по постам в порядке `created_at`, экранирование (`<`, `&`, кавычки) корректно; EPUB — читается как zip, первая запись `mimetype` без сжатия = `application/epub+zip`, есть `META-INF/container.xml`, `OEBPS/content.opf` с `dc:title`/`dc:creator`/`dc:language ru`, `nav.xhtml`, xhtml-главы с текстами и в правильном порядке; `--book-format fb2,epub` создаёт оба файла; имя файла `<author> - <title>.<ext>` (санитизация), `--book-title "{tag} — {author}"` подставляет значения, `--book-dir` уважается; посты одного тега из двух блогов → две книги; тег в другом регистре матчится; нет постов с тегом → exit 1, файлов нет; посты без `post.json` пропускаются с предупреждением;
   - `--make-book --json` — одна JSON-строка с `ok`, `download_path`, `books[]` (`tag`, `blog`, `title`, `author`, `posts`, `files`), абсолютные пути в `files`; `--list-tags`/`--make-book` не обращаются к сети (проверяется отсутствием сетевых зависимостей в путях кода).
2. Поведение без аргументов не изменилось (интерактивное меню); существующие публичные функции библиотеки компилируются с прежними сигнатурами (или только аддитивные изменения).
3. `README.md` содержит разделы про неинтерактивный режим, токены из файлов и книги/теги с примерами.
4. Ручная проверка на Linux (в автотесты не входит): команда скачивания с токен-файлами и `--json` → exit 0, в stdout одна JSON-строка, значения токенов отсутствуют в stdout/stderr; затем `--list-tags` на этом каталоге возвращает теги скачанных постов; `--make-book <тег> --book-format fb2,epub --json` создаёт открывающиеся книги.

## Вне рамок

- GUI (`src-tauri`, `frontend`), релизы/CI/Docker.
- Замена или удаление интерактивного меню.
- Получение токенов с нуля (OAuth device flow); приём секретов через argv/env.
- Модуль `boosty` в MCP `media-aggregate` — отдельное ТЗ; здесь только CLI-контракт под него.
- Встраивание изображений/обложек/аудио/видео в FB2/EPUB (не-текстовые блоки → текстовые пометки/ссылки), стили и вёрстка книг, оглавление по постам внутри FB2 (NCX для EPUB — по желанию, nav.xhtml обязателен).
- Онлайн-запрос тегов/постов через API при сборке книг; авто-обновление библиотеки перед сборкой; объединение постов разных блогов в одну книгу.
- «Логин/пароль» Boosty: авторизация — OAuth-токены (`access_token`, `refresh_token`, `device_id`), контракт — файлы токенов.

## Решения

| Тема | Решение (цитата пользователя) |
|---|---|
| Задача | «Напиши постановку для доработки boosty_downloader вот сюда C:\Develop\boosty_downloader» |
| Зачем доработка | «для Boosty - надо будет доработать, я его думаю форкну, чтобы можно было из passbolt передавать логины-пароли» → неинтерактивный CLI + токены из файлов, которые пишет sink Passbolt |
| Авторизация Boosty | По исходникам 0.22.1 (`core/src/config.rs`): `access_token` + `refresh_token` + `device_id`; файлы токенов читаются и обновляются, секреты не попадают в argv/логи/вывод |
| Секреты | «У меня есть https://github.com/kirillva/passbolt-mcp» → только файлы, никаких значений в аргументах/логах/ответах |
| Кто вызывает | «opencode на линукс-сервере будет стоять» → CLI запускается MCP-сервером `media-aggregate` (модуль `boosty` через `core/jobs.py`) как отвязанный процесс; нужны коды выхода и `--json` |
| Книги по тегам | «И флаг, чтобы собрать в книгу посты по тегу» → `--make-book <TAG>`, форматы `--book-format fb2\|epub` |
| Объединение по тегам, авторам и названиям | «возможность объединять посты в fb2/epub файлы по тегам (чтобы книги делать, по авторам и названиям)» → книга на (блог-автор, тег), метаданные author/title, имя файла `<author> - <title>.<ext>` |
| Список тегов | «И запрос который вернет список всех тегов» → `--list-tags`, JSON в stdout |
| Совместимость | «Давай следующие модули делать» → существующие меню/GUI и библиотечные функции не ломаем, доработка аддитивная |

## Открытые вопросы: нет
