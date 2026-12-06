# عملیات و استقرار

> پیش‌نیازهای کامل نصب (چه فایلی کنار باینری لازم است، پورت‌ها، TLS، مجوزها):
> [`REQUIREMENTS.md`](REQUIREMENTS.md).

## ساخت و اجرا

```bash
cargo build --release            # ~۲٫۳ مگابایت خروجی
./target/release/legalbrain doctor
./target/release/legalbrain serve
```

باینری خودکفاست: UI داخل خودش است و هیچ فایل ایستا لازم ندارد. کنارش فقط
دایرکتوری داده و یک راه برای دادن کلید مدل لازم است — فهرست کامل در
[`REQUIREMENTS.md`](REQUIREMENTS.md).

## سرویس systemd

```ini
# /etc/systemd/system/legalbrain.service
[Unit]
Description=Legal Brain
After=network-online.target

[Service]
User=legalbrain
Group=legalbrain
WorkingDirectory=/opt/legalbrain
EnvironmentFile=/etc/legalbrain.env
ExecStart=/opt/legalbrain/legalbrain serve
Restart=always
RestartSec=2
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=/var/lib/legalbrain

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload && sudo systemctl enable --now legalbrain
journalctl -u legalbrain -f
```

## پروکسی معکوس

```nginx
server {
    listen 443 ssl http2;
    server_name desk.example.com;
    client_max_body_size 16m;

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_http_version 1.1;
        # SSE
        proxy_set_header Connection "";
        proxy_buffering off;
        proxy_read_timeout 600s;
    }
}
```

- `proxy_buffering off` و `proxy_read_timeout` بلند برای جریان زنده ضروری است.
- پس از آن `LB_TRUST_PROXY=1` و `LB_SECURE_COOKIE=1` را تنظیم کنید.

## Docker

```dockerfile
FROM rust:1.82-slim AS build
WORKDIR /src
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
RUN useradd -r -u 10001 legalbrain
COPY --from=build /src/target/release/legalbrain /usr/local/bin/legalbrain
USER legalbrain
WORKDIR /var/lib/legalbrain
ENV LB_DATA_DIR=/var/lib/legalbrain/data LB_BIND=0.0.0.0:8080
EXPOSE 8080
VOLUME ["/var/lib/legalbrain"]
ENTRYPOINT ["legalbrain"]
CMD ["serve"]
```

```bash
docker build -t legalbrain .
docker run -d --name legalbrain -p 8080:8080 \
  -v legalbrain-data:/var/lib/legalbrain \
  -e LB_LLM_API_KEY=... -e LB_LLM_BASE_URL=... -e LB_LLM_MODEL=... \
  legalbrain
```

## پشتیبان‌گیری

همهٔ حالت در `LB_DATA_DIR` است:

```bash
tar czf legalbrain-$(date +%F).tgz -C /var/lib/legalbrain .
```

- پشتیبان‌گیری بدون توقف سرویس کافی است: هر فایل به‌صورت اتمی نوشته می‌شود،
  اما برای سازگاری کامل بهتر است در لحظهٔ کم‌بارگیری باشد.
- بازیابی: سرویس را متوقف کنید، دایرکتوری را جایگزین کنید، سرویس را
  بالا بیاورید.
- نشست‌ها در پشتیبان هستند؛ اگر نمی‌خواهید کاربران بیرون بیایند،
  `sessions.json` را نگه دارید.

## پایش

| نشانه | منبع |
|---|---|
| زنده بودن | `GET /healthz` (پاسخ ۲۰۰) |
| آمادگی | `GET /readyz` (فیلد `ready`، وضعیت مدل و دانش) |
| مصرف کلی | پنل مدیر → نمای کلی، یا `GET /api/admin/overview` |
| مصرف هر حساب | `GET /api/admin/usage` |
| ردپای حسابرسی | `GET /api/admin/audit` یا `data/audit/*.jsonl` |
| خطاها | `stderr` (پیام‌های `[lb-brain]`) |
| هزینه | `usage.cost_usd` هر اجرا و `usage.by_tier` در `GET /api/usage` |
| درس‌ها | `data/lessons.json` و صفحهٔ «حافظه» (`GET /api/memory`) |
| حریم داده | `GET /api/me` → `privacy`، اجرا → `privacy.totals`، پنل مدیر → نمای کلی |
| غربالگری ممنوعیت | `screening` در رکورد اجرا (verdict/red/yellow/hits) |
| کتابخانهٔ قالب | `GET/POST /api/templates`، نسخه‌ها، `diff?a=&b=` |
| ارسال‌های متوقف‌شده | `blocked: ["secret_detected"]` در `privacy.totals` و خطای همان گره |

اگر یک ردهٔ مدل از کار بیفتد، زنجیرهٔ جایگزینی خودکار به ردهٔ بعدی می‌رود؛
جزئیات در `usage.by_tier` و `tiers` همان اجرا دیده می‌شود. برای کنترل هزینه
می‌توان `LB_MODEL_POLICY=free` را موقتاً فعال کرد.

`/readyz` اگر مدل پیکربندی نشده باشد یادداشت می‌دهد؛ این حالت خطا نیست، اما
یعنی ایجنت‌ها نمی‌توانند کار کنند.

## غربالگری فهرست ممنوعیت

```bash
LB_WATCHLIST=./samples/watchlist.csv ./target/release/legalbrain serve
```

- فایل CSV است: `name,category,note`؛ خط‌های `#` و خط خالی نادیده گرفته می‌شوند.
- هر درخواست و متن پیوست‌ها در همان فرایند غربال می‌شود؛ نتیجه در
  `screening` رکورد اجرا می‌آید و در پاسخ به‌صورت برچسب قرمز/زرد دیده می‌شود.
- تطابق قرمز و زرد به «محدودیت‌ها» اضافه می‌شود و در پرامپت ایجنت‌ها هم می‌آید
  تا تحلیل بر پایهٔ آن نوشته شود.
- به‌روزرسانی فهرست: فایل را عوض کنید و سرویس را دوباره بالا بیاورید (نمایه در
  حافظه است). برای فهرست‌های بزرگ‌تر از چند ده هزار نام، آن را به سرویس جدا
  منتقل کنید؛ این پیاده‌سازی برای فهرست دفتر (چند هزار نام) طراحی شده است.

## گیت حریم داده در عمل

پیش‌فرض `LB_PRIVACY=balanced` است؛ برای تغییر، متغیر محیطی را ست کنید و سرویس
را دوباره بالا بیاورید. تغییر در زمان اجرا وجود ندارد و این عمدی است: سیاست
حریم داده نباید با یک کلیک در UI عوض شود.

```bash
curl -s -b jar http://localhost:8080/api/me | jq .privacy
```

```json
{
  "mode": "balanced", "mode_fa": "متعادل", "configured": true,
  "levels": { "router": "strict", "sub_agents": "strict",
              "agents": "balanced", "synthesis": "balanced" },
  "overrides": []
}
```

- شمارش ناشناس‌سازی هر اجرا در `privacy.totals` است
  (`total`، `categories`، `chars_in`/`chars_out`، `blocked`). این عدد مبنای
  گزارش انطباق است؛ هیچ مقدار اصلی در رکورد نیست.
- اگر `blocked` پرشد، یعنی متنی شبیه کلید/گذرواژه دیده شده و فراخوانی متوقف
  شده است. اجرا `FAILED` می‌شود؛ متن درخواست را از کلید پاک کنید یا سطح را
  از `enforce` به `strict` بردارید (اگر واقعاً می‌خواهید ارسال شود).
- کارایی: گیت فقط اسکن خطی است (`O(n)` روی نویسه‌ها) و هزینهٔ محسوسی به زمان
  پاسخ اضافه نمی‌کند؛ هیچ فراخوانی مدل اضافه‌ای ندارد.

## پشتیبان‌گیری از حافظه

`data/lessons.json` را همراه `users.json` و `executions/` پشتیبان بگیرید. درس‌ها
کوچک‌اند (هر درس یک جمله) و نوشتن اتمی است؛ حذف یک درس بلافاصله روی اجراهای
بعدی اثر می‌گذارد.

درس‌ها دو دامنه دارند: `agent` (کل ایجنت) و `agent/sub` (یک زیرایجنت). ترتیب
تزریق: قواعد سازمانی، سپس پرکاربردترین‌ها، سپس تازه‌ترین‌ها؛ و کل بلوک با
`LB_MAX_LESSON_CHARS` (پیش‌فرض ۱۲۰۰ نویسه) محدود می‌شود تا حافظه جای سند را
نگیرد.

### پیش‌نویس خودکار و فراموشی تدریجی

- اگر راستی‌آزمایی استناد، استناد بی‌منبع یا بند بدون پشتیبانی پیدا کند، موتور
  یک قاعدهٔ `status: "proposed"` برای همان ایجنت می‌سازد (رویداد
  `memory.proposed` در ردپای حسابرسی). این قاعده تا تأیید مدیر **بی‌اثر**
  است؛ در پنل مدیر → حافظه با برچسب «پیشنهاد خودکار» و دکمهٔ «تأیید» دیده
  می‌شود. پیش‌نویس تکراری ادغام می‌شود، نه تکرار.
- قاعده‌ای که یک سال (`DECAY_AFTER_MS`) در هیچ اجرایی به کار نرفته باشد، به
  محض وجود قواعد تازه‌تر از پرامپت کنار گذاشته می‌شود. `last_used_at` هر قاعده
  در `data/lessons.json` ثبت است.

## به‌روزرسانی

1. باینری جدید را بسازید و در مسیر دیگری بگذارید.
2. سرویس را متوقف کنید، باینری را جابه‌جا کنید، سرویس را بالا بیاورید.
3. اجراهای در حال انجام در حافظه‌اند و با توقف از دست می‌روند؛ در ساعت
   کم‌ترافیک به‌روزرسانی کنید.

ناسازگاری داده: نسخهٔ ۲ فقط `schema: "2.0"` را می‌نویسد و رکوردهای قدیمی را
با همان شکل می‌خواند. اگر رکوردی قابل تجزیه نباشد، از تاریخچه رد می‌شود و
سرویس متوقف نمی‌شود.

## عیب‌یابی

| نشانه | علت احتمالی | راه‌حل |
|---|---|---|
| `readyz` می‌گوید مدل پیکربندی نشده | `LB_LLM_API_KEY` خالی | کلید را تنظیم کنید |
| همهٔ اجراها `FAILED` با خطای شبکه | دامنهٔ مدل مسدود یا اشتباه | `legalbrain doctor` و `curl $LB_LLM_BASE_URL/models` |
| `429 too_many_attempts` در ورود | محدودیت IP | چند دقیقه صبر یا ورود از IP دیگر |
| `403 password_change_required` | گذرواژهٔ اولیه تعویض نشده | با همان حساب گذرواژه را عوض کنید |
| `409` در ساخت حساب | نام کاربری تکراری | نام دیگری انتخاب کنید |
| پاسخ‌ها استناد ندارند | کتابخانهٔ دانش خالی است | `data/knowledge/` را پر کنید و سرویس را دوباره اجرا کنید |
| جدول کاربران خالی در پنل | حساب‌های قدیمی‌تر از این نسخه | از CLI فهرست بگیرید: `legalbrain user list` |
| TLS backend گزارش نمی‌شود | کتابخانهٔ OpenSSL نیست | سرور پشت پروکسی TLS اجرا شود؛ یا `libssl3` نصب شود |

## کتابخانهٔ قالب: چرخهٔ کار

1. **ذخیرهٔ نسخهٔ اول** — «قالب‌ها» → «قالب تازه». اگر سند بندی داشته باشد که
   شماره ندارد، ذخیره رد می‌شود و متن همان بندها نشان داده می‌شود؛ شماره‌گذاری
   کنید (یا اگر عمداً بدون شماره است، با تأیید صریح ذخیره کنید — در ممیزی
   `forced: true` ثبت می‌شود).
2. **بازبینی** — هر ذخیره یک نسخهٔ تازه می‌سازد؛ نسخهٔ قبلی تغییر نمی‌کند، پس
   «کدام متن را امضا کردیم؟» همیشه پاسخ دارد.
3. **مقایسه** — روی نسخهٔ دوم به بعد، «مقایسه با نسخهٔ قبل» بندهای افزوده،
   حذف‌شده و تغییر‌یافته را با درصد شباهت نشان می‌دهد. تطبیق بر پایهٔ **شمارهٔ
   بند** است؛ جابه‌جایی بندها به‌صورت حذف+افزودن دیده می‌شود.
4. **استفاده** — «استفاده در درخواست» قالب را به درخواست بعدی می‌چسباند؛ متن
   مثل هر پیوست بازبینی می‌شود (بندها، بخش‌های غایب، جدول واقعیت‌ها) و ایجنت‌ها
   با بلوک `DOCUMENT AUDIT` کار می‌کنند.

سند ذخیره‌شده در `<data>/templates.json` است (متن خام + نسخه‌ها)؛ ساختار بندها
هر بار از متن استخراج می‌شود تا کتابخانه هرگز با آنچه پارسر می‌بیند اختلاف نداشته
باشد.

## نردبان رایگان: از کجا رایگان، از کجا پولی

فهرست ارائه‌دهنده‌های رایگان در `crates/lb-brain/data/free_providers.json` است؛ یک
زیرمجموعهٔ گزیده از پروژهٔ [Free-LLM](https://github.com/nejib1/Free-LLM) (لایسنس
MIT، اسنپ‌شات `277177b` — توضیح در `data/NOTICE.md`). فقط ارائه‌دهنده‌هایی که
endpoint سازگار با OpenAI دارند و پلن رایگانشان عمومی است در فهرست آمده‌اند.

**کشف خودکار**: هر کلیدی که در محیط باشد، ارائه‌دهنده‌اش را وارد نردبان می‌کند:

```bash
GROQ_API_KEY=...        # groq-cloud
OPENROUTER_API_KEY=...  # openrouter
GEMINI_API_KEY=...      # google-ai-studio
```

ترتیب نردبان همان ترتیب فایل است (Groq → Cerebras → OpenRouter → Google AI Studio
→ NVIDIA NIM → ModelScope → SiliconFlow → Z.AI → …). با `LB_FREE_PROVIDERS`
ترتیب را قفل می‌کنید و با `LB_FREE_PROVIDERS=none` خاموشش می‌کنید.

**نقطهٔ گذار به پولی** سه چیز است:

| تنظیم | معنا |
|---|---|
| `LB_FREE_MAX_PROVIDERS` | حداکثر چند ارائه‌دهندهٔ رایگان در نردبان (پیش‌فرض ۳) |
| `LB_FREE_DAILY_CALLS` | سهمیهٔ روزانهٔ فراخوانی رایگان (۰ = بی‌سقف)؛ پس از آن کار به ردهٔ پولی می‌رود |
| `LB_FREE_POLICY` | `prefer` (پیش‌فرض)، `off` (فقط پولی)، `only` (فقط رایگان؛ فراخوانی پولی خطاست) |

**رفتار در خطا**: اگر ارائه‌دهندهٔ رایگان ۴۲۹/۵۰۰/کلید نامعتبر/مدل منقضی بدهد،
همان فراخوانی به ارائه‌دهندهٔ بعدی و بعد به ردهٔ پولی می‌رود؛ هر تلاش با نام
`free:<slug>` و خطایش در رکورد اجرا ثبت می‌شود. گره‌های درخت اجرا فیلد
`provider` و `served_by` دارند، پس «چه کسی این متن را نوشت» حدس نیست.

**آنچه در فهرست نیست**: هیچ کلیدی در فایل داده نیست (آزمون واحد همین را بررسی
می‌کند)، و نام مدل‌ها ممکن است کهنه باشد؛ با `LB_FREE_<SLUG>_MODEL` یا
`LB_FREE_MODEL` بدون دست‌زدن به فایل عوضش کنید. برای مدل محلی، همان جایگاه
رایگان قدیمی `LB_LLM_FREE_*` هم کار می‌کند.

## کلیدها و هویت: دو سیاست میز کار

**کلیدها** را می‌توان در `secrets/keys.json` (git-ignored، `chmod 600`) یا در
`crates/lb-brain/data/keys.local.json` برای کامپایل داخل باینری نگه داشت؛ متغیر
محیطی همیشه اولویت دارد. `secrets.example.json` قالب را نشان می‌دهد و بنر در شروع
اجرا منبع و تعداد کلیدها را می‌گوید (هرگز خود کلید را).

**نام مدل هرگز به کاربر نمی‌رسد**: پرسش هویت با متن ثابت پاسخ داده می‌شود، پاسخ
مدل فیلتر می‌شود، و برای حساب غیرمدیر فیلدهای مدل از API حذف می‌شوند.
اگر برای عیب‌یابی می‌خواهید فیلتر متن را خاموش کنید: `LB_HIDE_MODEL_NAMES=0`
(پاسخ ثابت هویت در هر حالت می‌ماند).
