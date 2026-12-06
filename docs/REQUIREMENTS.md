# پیش‌نیازهای نصب روی سرور

این سند پاسخ یک پرسش است: **وقتی می‌خواهی Legal Brain را روی سرور نصب کنی، چه
چیزهایی باید کنارش باشد تا کار کند؟**

همهٔ ادعاهای این سند از خود کد می‌آید و با اجرای واقعی بررسی شده است. اگر جایی کد
و این سند اختلاف داشتند، **کد مرجع است**.

---

## ۱. خلاصهٔ یک‌خطی

**یک فایل اجرایی.** رابط کاربری (HTML/CSS/JS) داخل همان باینری جاسازی شده است
(`include_str!` در `crates/lb-api/src/lib.rs`)، دیتابیس بیرونی ندارد، به Node،
Python، Docker، Redis یا Postgres نیاز ندارد و در زمان اجرا هیچ درخواست شبکه‌ای
جز به سرویس مدل نمی‌فرستد.

```text
legalbrain          ۲.۳ مگابایت، تک‌فایل، x86_64
```

---

## ۲. چه فایلی کنارش می‌نشیند (و چه فایلی لازم نیست)

| مورد | لازم است؟ | توضیح |
|---|---|---|
| `legalbrain` (باینری) | **بله** | تنها فایل اجرایی. `serve` پیش‌فرض است. |
| دایرکتوری داده (`LB_DATA_DIR`) | **بله** | در اولین اجرا خودش ساخته می‌شود؛ باید قابل نوشتن باشد. |
| `secrets/keys.json` یا متغیرهای محیطی | **بله، یکی از دو** | کلید مدل. بدون آن سامانه بالا می‌آید ولی هیچ اجرایی موفق نمی‌شود. |
| `LB_ADMIN_PASSWORD` (یا رمز تولیدی یک‌باره) | **بله، برای اولین اجرا** | ساخت حساب مدیر. اگر ست نشود، رمزی تولید و یک‌بار در ترمینال چاپ می‌شود. |
| دایرکتوری پیکره (`LB_KNOWLEDGE_DIR`) | اختیاری | بدون آن، ایجنت‌ها صریح می‌گویند «منبعی بازیابی نشد». |
| `watchlist.csv` (`LB_WATCHLIST`) | اختیاری | غربالگری تحریم/ PEP محلی. بدون آن، همین را در پاسخ اعلام می‌کند. |
| فایل‌های UI (`index.html`, `app.js`, `styles.css`) | **نه** | داخل باینری هستند. |
| `node` / `npm` / `python` | **نه** | نه برای اجرا، نه برای ساخت. |
| دیتابیس (Postgres/MySQL/SQLite) | **نه** | ذخیره‌سازی JSON اتمیک روی دیسک. |
| Redis / صف پیام | **نه** | کارها در تردهای همان فرایند اجرا می‌شوند. |
| فونت، CDN، تصویر بیرونی | **نه** | CSP فقط `'self'` را مجاز می‌داند. |
| LibreOffice (`soffice`) | اختیاری | فقط برای خروجی **PDF**. بدون آن، Word کار می‌کند و PDF با پیام روشن `501` رد می‌شود. تایپوگرافی فارسی در PDF به موتور شکل‌دهی حروف و فونت جاسازی‌شده نیاز دارد و این کار را به LibreOffice می‌سپاریم. |

**اختیاری ولی مفید:** `samples/knowledge/` (پیکرهٔ نمونه) و
`samples/watchlist.csv` — هر دو فقط برای دمو/آزمون.

### خروجی سند

- **Word (`.docx`)**: همیشه کار می‌کند و هیچ پیش‌نیازی ندارد؛ بستهٔ Word داخل
  خود باینری ساخته می‌شود (بدون crate). پاراگراف‌های فارسی راست‌به‌چپ و
  پاراگراف‌های انگلیسی چپ‌به‌راست می‌شوند و `{+…+}`/`{-…-}` به تغییرات
  ردگیری‌شدهٔ Word تبدیل می‌شود.
- **PDF**: با تبدیل همان فایل Word:

  ```bash
  # Debian/Ubuntu
  apt-get install -y libreoffice-writer
  # اگر باینری جای دیگری است:
  LB_SOFFICE=/usr/lib/libreoffice/program/soffice
  ```

  نبودن LibreOffice خطا نیست: `GET /api/executions/{id}/export.pdf` با
  `501 pdf_converter_missing` پاسخ می‌دهد و در `publisher.pdf_unavailable`
  هم نوشته می‌شود.

### شکاف‌های شناخته‌شده

- **OCR سند اسکن‌شده**: پیوست‌ها متن‌اند. PDF مهرشده یا تصویر آگهی روزنامهٔ رسمی
  خوانده نمی‌شود؛ برای آن باید سرویس OCR جداگانه‌ای جلوی سامانه گذاشت.
- **خطای شکل‌دهی فارسی در PDF دست‌ساز**: عمداً پیاده نشده؛ اگر LibreOffice نباشد
  سند را خراب تحویل نمی‌دهیم.

---

## ۳. ساختار پیشنهادی روی سرور

```text
/opt/legalbrain/
  legalbrain                  ← تنها باینری (0755، مالک root)
  secrets/keys.json           ← اختیاری، 0600، مالک کاربر سرویس
/etc/legalbrain.env           ← متغیرهای محیطی (0600، مالک root)
/var/lib/legalbrain/          ← LB_DATA_DIR (0700، مالک کاربر سرویس)
  users.json                    حساب‌ها، نقش‌ها، سهمیه‌ها
  sessions.json                 توکن نشست‌ها (هش‌شده)
  usage.json                    شمارندهٔ ماهانهٔ مصرف
  executions/<YYYY-MM>/*.json   رکورد کامل هر اجرا
  audit/<YYYY-MM>.jsonl         ردپای حسابرسی، فقط افزودنی
  knowledge/                    پیکرهٔ پیش‌فرض (اگر LB_KNOWLEDGE_DIR ست نشود)
```

نکتهٔ مسیرها: `secrets/keys.json` نسبت به **دایرکتوری جاری فرایند** خوانده می‌شود،
پس `WorkingDirectory=/opt/legalbrain` در یونیت systemd را ست کن یا مسیر مطلق را با
`LB_SECRETS_FILE` بده.

یونیت systemd و تنظیم nginx در [`docs/OPERATIONS.md`](OPERATIONS.md) آمده است.

---

## ۴. پیش‌نیازهای سیستم

| مورد | حداقل | یادداشت |
|---|---|---|
| سیستم‌عامل | Linux x86_64 | باینری همین‌جا روی `x86_64` و glibc ۲.۳۶ ساخته و اجرا شده است. |
| glibc | ۲.۳۱+ | برای ARM یا توزیع قدیمی‌تر، از سورس بساز. |
| `libgcc_s`, `libm`, `libc` | استاندارد | وابستگی‌های `ldd` همین سه مورد است. |
| TLS خروجی | `libssl3` **یا** `curl` | برای فراخوانی سرویس مدل. اگر هیچ‌کدام نبود: `LB_HTTP_CLIENT=curl` یا `libssl3` نصب کن. |
| `ca-certificates` | بله | تا HTTPS سرویس مدل معتبر شناخته شود. |
| پورت | `8080/tcp` | قابل تغییر با `LB_BIND`. |
| دسترسی خروجی | HTTPS به سرویس مدل | هیچ تماس بیرونی دیگری لازم نیست. |
| حافظه | ~۵۰ مگابایت پایه | با ۳۲ worker و اجرای هم‌زمان چند ایجنت، ۲۰۰–۳۰۰ مگابایت را در نظر بگیر. |
| CPU | ۱ هسته کافی | کار سنگین روی سرویس مدل است، نه این‌جا. |
| دیسک | ~۲۰۰ مگابایت + رکوردها | هر اجرا یک JSON کوچک؛ برای نگهداری طولانی، سیاست پاک‌سازی بگذار. |
| Rust (فقط برای ساخت) | rustc ≥ ۱.۷۰ | فضای کاری بدون هیچ crate؛ ساخت آفلاین ممکن است. |

---

## ۵. متغیرهایی که باید ست شوند

### حداقلِ کارکننده

```bash
LB_BIND=0.0.0.0:8080
LB_DATA_DIR=/var/lib/legalbrain
LB_ADMIN_PASSWORD='یک-رمز-قوی-و-یکتا'
LB_LLM_BASE_URL=https://api.example.com/v1
LB_LLM_MODEL=<نام مدل>
LB_LLM_API_KEY=<کلید>
```

یا به‌جای سه خط آخر، کلید را در فایل بگذار (توضیح در بخش ۶) و ارائه‌دهندهٔ رایگان
را با نردبان `LB_FREE_*` پیکربندی کن.

### توصیه‌شده برای سرور واقعی

| متغیر | پیش‌فرض | چرا |
|---|---|---|
| `LB_TRUST_PROXY=1` | خاموش | پشت nginx، تا محدودیت نرخ و لاگ، IP واقعی را ببیند. |
| `LB_SESSION_HOURS` | `12` | عمر نشست. |
| `LB_MAX_BODY_MB` | `12` | سقف بدنهٔ درخواست (بارگذاری سند). |
| `LB_PRIVACY` | `balanced` | سطح گیت حریم داده (`off|balanced|strict|enforce`). |
| `LB_MAX_PARALLEL` | داخلی | سقف شاخه‌های هم‌زمان. |
| `LB_LLM_TIMEOUT_SECS` | `120` | مهلت هر فراخوانی مدل. |
| `LB_HTTP_WORKERS` | `32` | تردهای سرویس (هر اتصال SSE یک ترد می‌گیرد). |
| `LB_SECRETS_FILE` | — | مسیر مطلق فایل کلید. |
| `LB_KNOWLEDGE_DIR` | `<data>/knowledge` | پیکرهٔ واقعی. |
| `LB_WATCHLIST` | — | CSV تحریم/PEP. |
| `LB_HIDE_MODEL_NAMES` | روشن | `0` فیلتر نام مدل در متن را خاموش می‌کند (پاسخ ثابت هویت می‌ماند). |

فهرست کامل و به‌روز: `legalbrain --help` و [`.env.example`](../.env.example).

---

## ۶. کلیدها: دو راه، هر دو مجاز

```bash
# راه ۱ — محیط (اولویت دارد، برای کانتینر/CI)
LB_LLM_API_KEY=...
GROQ_API_KEY=...
```

```json
// راه ۲ — فایل داخل پروژه (git-ignored، chmod 600)
// secrets/keys.json
{
  "free": { "groq-cloud": "gsk_...", "openrouter": "sk-or-..." },
  "llm": { "api_key": "..." }
}
```

ترتیب خواندن: محیط → `LB_SECRETS_FILE` → `secrets/keys.json` →
`secrets.json` → `<LB_DATA_DIR>/secrets.json` → فایلِ کامپایل‌شده در باینری (اگر
`crates/lb-brain/data/keys.local.json` هنگام ساخت وجود داشته باشد).

بنر شروع، منبع را چاپ می‌کند و اگر فایل برای بقیهٔ کاربران سیستم خواندنی باشد
هشدار `chmod 600` می‌دهد. کلید هرگز در لاگ، رکورد یا پاسخ API نمی‌آید.

> هشدار صادقانه: کلیدی که داخل باینری کامپایل شود از باینری قابل استخراج است. فایل
> `600` بیرون از باینری امن‌تر است.

---

## ۷. شبکه، TLS و پروکسی

- **سرور خودش TLS ندارد**؛ HTTP/1.1 ساده سرو می‌کند. برای HTTPS، پروکسی
  (nginx/Caddy) جلوی آن بگذار. همان‌جا `X-Forwarded-For` را بده و
  `LB_TRUST_PROXY=1` را ست کن.
- **SSE**: `proxy_buffering off;` و `proxy_read_timeout` حداقل ۵۰۰ ثانیه (کل اجرا
  تا ۴۲۰ ثانیه مجاز است). بدون این، جریان زنده وسط کار قطع می‌شود.
- `client_max_body_size` را با `LB_MAX_BODY_MB` هم‌تراز کن.
- فایروال: فقط پورت پروکسی بیرون باشد؛ `8080` روی `127.0.0.1` بماند.

---

## ۸. مجوزها و پشتیبان‌گیری

```bash
useradd --system --home /opt/legalbrain --shell /usr/sbin/nologin legalbrain
install -d -o legalbrain -g legalbrain -m 0700 /var/lib/legalbrain
install -m 0600 -o legalbrain -g legalbrain secrets/keys.json /opt/legalbrain/secrets/keys.json
```

- `LB_DATA_DIR` = `0700` برای کاربر سرویس.
- `secrets/keys.json` و `.env` = `0600`.
- پشتیبان روزانهٔ **کل** `LB_DATA_DIR` کافی است (همه‌چیز JSON است).
- کلیدها را در همان پشتیبان نگذار، یا پشتیبان را رمزگذاری کن.

---

## ۹. بررسی اینکه درست نصب شده

```bash
./legalbrain doctor      # پیکربندی، دسترسی دیسک، پیکره، کلیدها، تماس واقعی با مدل
curl -s localhost:8080/healthz
# {"status":"ok","service":"legalbrain","version":"2.0.0"}
```

بنر `serve` باید این خطوط را نشان دهد: `listening`، `data`، `models`، `secrets`،
`privacy`، `knowledge`، `agents`، `routes`. اگر `privacy` هشدار داد، نام ایجنت یا
مقدار سطح غلط است (بخش حریم داده در [`SECURITY.md`](SECURITY.md)).

---

## ۱۰. ارتقا

```bash
systemctl stop legalbrain
install -m 0755 legalbrain-<نسخه> /opt/legalbrain/legalbrain
systemctl start legalbrain
```

`LB_DATA_DIR` را دست نزن. فرمت رکوردها JSON و افزایشی است؛ نسخه‌های تازه فیلد
اضافه می‌کنند و نسخهٔ قدیمی فیلد ناشناس را نگه می‌دارد. برای برگشت، باینری قبلی را
نگه دار — تغییر اسکیمای مخرب نداریم، ولی رکوردهای نوشته‌شده با نسخهٔ نو ممکن است
فیلدهای تازه داشته باشند.

---

## ۱۱. محدودیت‌های صادقانه

1. **بدون کلید مدل، سامانه بی‌فایده است**: بالا می‌آید، ورود کار می‌کند، ولی هر
   اجرا با «مدل پیکربندی نشده» تمام می‌شود. `doctor` این را می‌گوید.
2. **TLS در خود باینری نیست** — پروکسی الزامی است.
3. **غربالگری تحریم محلی است**: بدون `LB_WATCHLIST` هیچ فهرستی در کار نیست و پاسخ
   همین را اعلام می‌کند؛ این جایگزین بررسی رسمی نیست.
4. **تک‌فرایندی**: کارها در تردهای همین فرایندند. برای چند سرور، نشست/داده مشترک
   وجود ندارد؛ یک نمونه پشت یک پروکسی با session sticky یا یک نمونه.
5. **بکاپ = مسئولیت تو**: هیچ نسخه‌گذاری خودکار داده در باینری نیست.

---

## English summary

One file: a 2.3 MB Linux x86_64 binary with the UI embedded. Alongside it you need
a writable data directory (JSON files, created on first run), one way to supply a
model key (environment or a `0600` `secrets/keys.json`), and an
`LB_ADMIN_PASSWORD` for the first boot. No node, no python, no database, no Redis,
no CDN, no static assets. No server-side TLS: put nginx or Caddy in front and keep
`8080` on loopback, with SSE buffering off and a ≥500 s read timeout. The only
outbound connection is HTTPS to the model endpoint (needs `libssl3` or `curl` and
`ca-certificates`). `legalbrain doctor` and `GET /healthz` verify the install.
