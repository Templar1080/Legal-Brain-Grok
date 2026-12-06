# Legal Brain 2.0, on Grok

> **Runs on the xAI Grok API.** Every tier (router, scope gate, the 24 sub-agents,
> the four-stage Final Orchestrator and deep mode) calls `grok-4.7` at
> `https://api.x.ai/v1` by default. Set `XAI_API_KEY` (or `LB_LLM_API_KEY`) and run
> `./target/release/legalbrain serve`. Nothing else is required.
>
> ```bash
> cargo build --release
> export XAI_API_KEY=xai-...
> ./target/release/legalbrain doctor   # checks the Grok endpoint is reachable
> ./target/release/legalbrain serve    # http://localhost:8080
> ```
>
> The privacy gate anonymises names, case numbers and contact data before any
> payload reaches Grok and re-identifies the answer locally, so client files never
> leave the process in clear text. Author: Ali Nazari Farsani (X: @Futurepopejuliu).


> میز کار حقوقی چندعامله — یک باینری Rust، بدون وابستگی بیرونی، با کنترل کامل دسترسی.
>
> A multi-agent legal desk in a single Rust binary: no third-party crates, no
> external services, per-user agent grants and full usage accounting.

---

## فهرست

- [این سیستم چیست](#این-سیستم-چیست)
- [چه چیزی حذف شد](#چه-چیزی-حذف-شد)
- [ساختار فرمان: چهار شاخه](#ساختار-فرمان-چهار-شاخه)
- [معماری در یک نگاه](#معماری-در-یک-نگاه)
- [کارایی اندازه‌گیری‌شده](#کارایی-اندازهگیریشده)
- [شروع سریع](#شروع-سریع)
- [پیکربندی](#پیکربندی)
- [خط فرمان](#خط-فرمان)
- [مدل دسترسی و امنیت](#مدل-دسترسی-و-امنیت)
- [داده‌ها روی دیسک](#دادهها-روی-دیسک)
- [کتابخانهٔ دانش](#کتابخانهٔ-دانش)
- [رابط کاربری](#رابط-کاربری)
- [تست و کیفیت](#تست-و-کیفیت)
- [English summary](#english-summary)

---

## این سیستم چیست

Legal Brain یک میز کار حقوقی است که در آن کاربر یک درخواست حقوقی می‌نویسد و
چند ایجنت تخصصی به‌صورت موازی روی آن کار می‌کنند: مسیریاب ابتدا تشخیص می‌دهد
کاربر چه می‌خواهد، سپس یک یا چند ایجنت تخصصی اجرا می‌شوند، سپس یک لایهٔ
جمع‌بندی یافته‌ها را در یک پاسخ واحد با استناد تلفیق می‌کند. کل این مسیر —
تشخیص دامنه، انتخاب ایجنت، اجرای موازی، تلفیق، اندازه‌گیری مصرف و ثبت — داخل
یک باینری واحد انجام می‌شود.

سه قاعدهٔ سخت در طراحی وجود دارد:

1. **فقط کار حقوقی.** درخواست‌های بی‌ربط (نوشتن ایمیل شخصی، ترجمه، کد،
   آشپزی) پیش از رسیدن به مدل، به‌صورت قطعی و بدون هزینه رد می‌شوند.
2. **هر کاربر فقط ایجنت‌های خودش را می‌بیند.** فهرست ایجنت‌ها در سرور فیلتر
   می‌شود؛ نه در مرورگر.
3. **هر توکن شمرده می‌شود.** مصرف ماهانه برای هر حساب ثبت می‌شود و مدیر
   می‌تواند سقف بگذارد یا سقف را پایین بیاورد.

## چه چیزی حذف شد

نسخهٔ قبلی این مخزن یک پلتفرم بزرگ‌تر بود. طبق تصمیم صریح کارفرما، این بخش‌ها
به‌طور کامل حذف شدند (بدون فلگ، بدون کد مرده، بدون آرشیو):

| حذف‌شده | توضیح |
|---|---|
| سامانهٔ قرارداد | ویزارد ساخت قرارداد، بایگانی، چرخهٔ عمر، پورتفولیو |
| داشبوردها و گزارش‌ها | داشبورد نقشی، گزارش ماهانه، نمودارهای مدیریتی |
| پشتهٔ قبلی | Python/FastAPI، Go router، React frontend، سیاست‌ها و اسکریپت‌های deploy آن |

آنچه ماند و بازنویسی شد: **هوش قرارداد** به‌عنوان یکی از چهار شاخهٔ تخصصی،
به‌همراه موتور چندعامله، احراز هویت، و رابط کاربری.

## ساختار فرمان: چهار شاخه

سامانه یک چت با ایجنت‌های قابل انتخاب نیست؛ یک ساختار فرمان است. JEV (مسیریاب
اصلی) درخواست را می‌خواند، شاخه‌های لازم را انتخاب می‌کند و هماهنگ‌کنندهٔ نهایی
همیشه آخرین مرحله است. شاخه‌های تخصصی **دقیقاً چهار** هستند:

| شناسه | نام فارسی | نام انگلیسی | مأموریت |
|---|---|---|---|
| `research` | پژوهش حقوقی | Deep Research | پاسخ مستند با استناد دقیق و تنقیح |
| `due_diligence` | بررسی دقیق | Due Diligence | بازبینی اسناد، احراز شرکت، دروازهٔ ریسک معامله |
| `contract` | هوش قرارداد | Contract Intelligence | نقد بند، ریسک ایران‌محور، پیش‌نویس و ردلاین |
| `compliance` | انطباق و مقررات | Compliance & Regulatory | تحریم، پول‌شویی، تعزیرات، حاکمیت |

دو ایجنت **پشتیبان** هم وجود دارد (`litigation`، `web_research`) که با
انتخاب صریح یا مسیریابی فعال می‌شوند. «مهندسی قالب» یک مسیر پیش‌نویس شرطی
داخل شاخهٔ قرارداد است و «کنترل کیفیت نهایی» کار هماهنگ‌کنندهٔ نهایی؛ شاخهٔ
هفتمی وجود ندارد.

### ۲۴ زیرایجنت در چهار موج

هر شاخه تیم خودش را دارد: پژوهش ۷، بررسی دقیق ۶، قرارداد ۷، انطباق ۴ —
**۲۴ زیرایجنت**. تیم هر شاخه در موج‌های شماره‌دار اجرا می‌شود:

1. **موج ۱** — دریافت و جست‌وجو (پیدا کردن ماده، سند، ریسک)
2. **موج ۲** — تحلیل و راستی‌آزمایی
3. **موج ۳** — آزمون فشار (ناسازگاری، ردلاین)
4. **موج ۴** — دروازه (ریسک معامله، کنترل کیفیت)

موج‌ها به ترتیب و اعضای هر موج موازی اجرا می‌شوند. هر زیرایجنت گزارش
ساختیافته می‌دهد: `ادعا | مستند | binding|persuasive|advisory | high|medium|low`
و روی گرهٔ خودش هم دیده می‌شود. هر پرامپت یک بند «نظم حقوق ایران» دارد:
تنقیح و نسخ پیش از استناد، تفکیک رأی وحدت رویه از نظر مشورتی، ریال در برابر
تومان، تاریخ جلالی، و ربا در برابر وجه التزام.

### هماهنگ‌کنندهٔ نهایی در چهار مرحله

1. **حل تعارض** — اختلاف شاخه‌ها پیدا و در صورت نیاز به JEV بازگردانده می‌شود
   (حداکثر ۲ چرخه)؛ هرچه حل نشود به وکیل ارجاع می‌شود.
2. **کنترل استناد، نسخ و واقعیت** — هر `[n]` باید در منابع باشد و منبعِ دارای
   نشانهٔ نسخ پرچم می‌خورد.
3. **جمع‌بندی اجرایی** — یک پاسخ واحد؛ سپس دروازهٔ ۲ (امضای وکیل) اگر فعال باشد.
4. **انتشار** — فایل `.docx` دوزبانه با تغییرات ردگیری‌شده؛ PDF با LibreOffice.

### مسیریابی مدل: کار سبک رایگان، کار سنگین پرداختی

هر فراخوانی مدل از استخری از جایگاه‌ها می‌گذرد و ردهٔ کار تعیین می‌کند کدام
جایگاه اول امتحان شود:

| ردهٔ کار | زنجیره | نمونه |
|---|---|---|
| Light | `free → standard → premium` | مسیریاب، دروازهٔ دامنه، همهٔ ۲۴ زیرایجنت |
| Standard | `standard → free → premium` | ایجنت‌های تخصصی |
| Deep | `premium → standard → free` | جمع‌بندی نهایی، یا کل ایجنت‌ها با دکمهٔ «عمیق» |

اگر جایگاهی در دسترس نباشد یا خطا بدهد، خودکار به جایگاه بعدی می‌رود و ردهٔ
واقعی هر گره در رکورد اجرا ثبت می‌شود. بنابراین با یک کلید رایگان هم کار
می‌کند و با افزودن کلید پرداختی، فقط کارهای سنگین به آن می‌روند.

### حافظه و یادگیری از اصلاح‌ها

زیر هر پاسخ دکمهٔ **«اصلاح پاسخ»** هست. کاربر می‌نویسد کار باید چطور انجام شود
(و اگر بخواهد، پاسخ درست را هم می‌نویسد)؛ آن جمله به «درس» همان ایجنت تبدیل
می‌شود و از اجرای بعدی در پرامپت او می‌نشیند. مدیر می‌تواند قاعدهٔ **سازمانی**
بسازد یا درس کاربر را به قاعدهٔ سازمانی ارتقا دهد. صفحهٔ «حافظه» همهٔ
درس‌های قابل اعمال را گروه‌بندی‌شده نشان می‌دهد. هیچ درسی به کاربر بازگو
نمی‌شود، فقط رفتار ایجنت را عوض می‌کند.

`web_research` عمداً بدون ابزار خروج به وب تعریف شده است؛ چون این استقرار
هیچ اتصال خروجی ندارد، در رابط کاربری با برچسب «در دسترس نیست» نمایش داده
می‌شود و مسیریاب هرگز آن را انتخاب نمی‌کند.

## معماری در یک نگاه

```
        ┌────────────── مرورگر ──────────────┐
        │  SPA (بدون build، داخل باینری)     │
        └───────────────┬────────────────────┘
                        │  HTTP + SSE
┌───────────────────────▼────────────────────────────────────────────┐
│ legalbrain (bin)                                                   │
│  serve · doctor · user list/add/password · version                 │
├────────────────────────────────────────────────────────────────────┤
│ lb-api    مسیرها، احراز هویت، CSRF، محدودیت نرخ، فایل‌های UI        │
│ lb-brain  دروازه → JEV → ایجنت‌های موازی → هماهنگ‌کنندهٔ نهایی → ثبت │
│ lb-store  حساب‌ها، نشست‌ها، اجراها، شمارندهٔ مصرف، ردپای حسابرسی     │
│ lb-net    سرور و کلاینت HTTP/1.1، SSE، TLS اختیاری (dlopen)         │
│ lb-crypto SHA-256، HMAC، PBKDF2، توکن تصادفی، شناسهٔ مرتب‌شدنی      │
│ lb-json   JSON ترتیبی، تجزیهٔ سختگیرانه، رندر فشرده                 │
└────────────────────────────────────────────────────────────────────┘
                        │  HTTPS (OpenAI-compatible /chat/completions)
                        ▼
              سرویس مدل زبانی (خارج از این مخزن)
```

جریان یک درخواست:

1. **دروازهٔ دامنه** (`scope.rs`): تشخیص قطعی کار حقوقی/بی‌ربط با کلیدواژه و
   نرمال‌سازی فارسی؛ در موارد مبهم، حکم مدل گرفته می‌شود. خروجی بی‌ربط →
   پاسخ مؤدبانه و ثبت وضعیت `REFUSED` بدون هزینهٔ مدل برای ایجنت‌ها.
2. **مسیریاب** (`orchestrator::route`): برنامهٔ قطعی کلیدواژه‌ای؛ اگر اطمینان
   کمتر از ۰٫۵۵ بود، مسیریاب مدل (`{"agent","also","confidence","reason"}`)
   فراخوانی می‌شود. انتخاب صریح کاربر همیشه مقدم است.
3. **حافظه**: درس‌های همان ایجنت (پیش‌فرض ۶ تا) خوانده و به پرامپت اضافه می‌شود.
4. **واگذاری موازی**: همهٔ ایجنت‌های انتخاب‌شده هم‌زمان شروع می‌کنند (پیش‌فرض ۳
   هم‌زمان، `LB_MAX_PARALLEL`)؛ هیچ شاخه‌ای منتظر شاخهٔ دیگر نمی‌ماند. هر ایجنت
   اول تیمش را در موج‌ها روی مدل رایگان می‌فرستد و بعد خودش جمع‌بندی می‌کند.
5. **هماهنگ‌کنندهٔ نهایی**: گرهٔ `synthesis` (`stage=final_orchestrator`) همیشه
   آخرین مرحله است — حتی با یک شاخه — و `depends_on` همهٔ ایجنت‌های همان اجرا را
   دارد. در دو مرحله (اندیشه، سپس متن) یافته‌ها را با استنادها یکپارچه می‌کند و
   تناقض‌ها را صریح می‌نویسد.
6. **ثبت**: رکورد کامل اجرا (شامل گره‌های ایجنت و زیرایجنت، اندیشه‌ها، ردهٔ
   مدل، هزینه، خطاها، محدودیت‌ها و مصرف) روی دیسک ذخیره می‌شود، سپس رویداد
   `done` منتشر می‌شود.

## کارایی اندازه‌گیری‌شده

اندازه‌گیری روی همین محیط توسعه (build با `--release`، بدون مدل واقعی و
همراه با یک مدل ماک محلی):

| سنجه | مقدار |
|---|---|
| حجم باینری | **۱٫۴ مگابایت** (strip شده) |
| RAM در حال کار (RSS) با ۳۳ ترد | **۵٫۴ مگابایت** |
| توان عبور `/healthz` (۲۴ رشتهٔ موازی) | **≈ ۷٬۳۰۰ درخواست بر ثانیه** |
| تأخیر نمونه | p50 ≈ ۲٫۲ms، p99 ≈ ۱۱٫۶ms |
| وابستگی بیرونی | **صفر** (کل پشته با `std`) |
| زمان تست کامل | ≈ ۲ ثانیه (۷۴ تست) |

دلیل این اعداد: بدون runtime سنگین، بدون ORM، بدون فریم‌ورک وب، بدون
Garbage Collector، و بدون بارگذاری دارایی‌های خارجی در مرورگر.

## شروع سریع

نیازمندی: Rust پایدار (۱٫۷۴ یا بالاتر) و یک endpoint سازگار با OpenAI.

```bash
# ۱) ساخت
cargo build --release

# ۲) اجرا (بدون هیچ متغیر محیطی هم کار می‌کند)
./target/release/legalbrain serve

# ۳) مرورگر
#    http://localhost:8080
```

در اولین اجرا، اگر `LB_ADMIN_PASSWORD` تعیین نشده باشد، یک گذرواژهٔ یک‌باره
روی ترمینال چاپ می‌شود:

```
  ┌──────────────────────────────────────────────┐
  │  INITIAL ADMINISTRATOR PASSWORD (once)       │
  │  kQ7m-Xr2t-Pa9w                              │
  └──────────────────────────────────────────────┘
  Sign in, then choose a new password. This value is not stored.
```

با آن وارد شوید؛ سامانه پیش از هر کار دیگری شما را مجبور به انتخاب گذرواژهٔ
تازه می‌کند. سپس در بخش **مدیریت** می‌توانید حساب بسازید و برای هر حساب
مشخص کنید به کدام ایجنت‌ها دسترسی داشته باشد.

اتصال مدل:

```bash
export LB_LLM_BASE_URL=https://api.x.ai/v1
export LB_LLM_MODEL=grok-4.7
export LB_LLM_API_KEY=xai-...   # یا XAI_API_KEY
./target/release/legalbrain serve
```

پیش از استقرار، `legalbrain doctor` را اجرا کنید: دایرکتوری داده، کتابخانهٔ
دانش، موتور TLS، منبع تصادفی و دسترسی‌پذیری مدل را بررسی می‌کند.

## پیکربندی

همهٔ متغیرها اختیاری‌اند و مقدار پیش‌فرض دارند (نمونه در `.env.example`).

| متغیر | پیش‌فرض | توضیح |
|---|---|---|
| `LB_BIND` | `0.0.0.0:8080` | آدرس شنود |
| `LB_DATA_DIR` | `./data` | ریشهٔ داده‌ها |
| `LB_KNOWLEDGE_DIR` | `<data>/knowledge` | پیکرهٔ دانش (BM25) |
| `LB_HTTP_WORKERS` | `32` | تردهای سرویس‌دهی (۴ تا ۲۵۶) |
| `LB_MAX_BODY_MB` | `12` | سقف بدنهٔ درخواست |
| `LB_TRUST_PROXY` | `false` | اعتماد به `X-Forwarded-For` |
| `LB_LLM_BASE_URL` | `https://api.x.ai/v1` | آدرس مدل (جایگاه استاندارد) |
| `LB_LLM_MODEL` | `grok-4.7` | نام مدل |
| `LB_LLM_API_KEY` | — | کلید مدل |
| `LB_LLM_FREE_BASE_URL/MODEL/API_KEY` | همان بالا | جایگاه رایگان (کار سبک، همهٔ زیرایجنت‌ها) |
| `LB_LLM_PREMIUM_BASE_URL/MODEL/API_KEY` | خالی | جایگاه پرداختی (جمع‌بندی و حالت عمیق) |
| `LB_LLM_STANDARD_*` | همان `LB_LLM_*` | نام صریح جایگاه استاندارد (اختیاری) |
| `LB_LLM_{FREE,STANDARD,PREMIUM}_COST_PER_1K` | `0` | هزینهٔ هر هزار توکن برای گزارش هزینه |
| `LB_LLM_TIMEOUT_SECS` | `150` | مهلت هر فراخوانی |
| `LB_LLM_MAX_TOKENS` | `2048` | سقف توکن خروجی |
| `LB_LLM_TEMPERATURE` | `0.2` | دمای نمونه‌گیری |
| `LB_LLM_STREAM` | `true` | جریان‌سازی SSE |
| `LB_MODEL_POLICY` | — | قفل همهٔ فراخوانی‌ها روی `free`/`standard`/`premium` |
| `LB_MAX_PARALLEL` | `3` | ایجنت‌های موازی (۱ تا ۴) |
| `LB_MAX_LESSONS` | `6` | حداکثر درس تزریق‌شده به هر ایجنت (۰ تا ۲۰) |
| `LB_SESSION_HOURS` | `12` | عمر نشست (۱ تا ۷۲۰) |
| `LB_SECURE_COOKIE` | `false` | کوکی فقط روی HTTPS |
| `LB_TLS_INSECURE` | `false` | رد گواهی TLS (فقط آزمایشگاه) |
| `LB_ADMIN_USERNAME` | `admin` | نام حساب مدیر اولیه |
| `LB_ADMIN_PASSWORD` | تولیدشده | گذرواژهٔ اولیه (ضعیف رد می‌شود) |

## خط فرمان

```
legalbrain serve                          اجرای سرور (حالت پیش‌فرض)
legalbrain doctor                         بررسی سلامت استقرار
legalbrain user list                      فهرست حساب‌ها
legalbrain user add <name> [--role admin|member] [--name "نام"]
                          [--agents research,contract] [--tokens N] [--requests N]
legalbrain user password <name>           بازنشانی گذرواژه (یک‌بار چاپ می‌شود)
legalbrain version
legalbrain help
```

نمونه:

```bash
./target/release/legalbrain user add sara --name "سارا محمدی" \
    --agents research,contract --tokens 500000 --requests 300
```

## مدل دسترسی و امنیت

- **نقش‌ها**: `admin` و `member`. مدیر حساب می‌سازد، ایجنت‌های هر حساب را
  تعیین می‌کند، سقف مصرف می‌گذارد، گذرواژه را بازنشانی و نشست‌ها را باطل
  می‌کند. آخرین مدیر فعال را نمی‌توان غیرفعال یا حذف کرد.
- **گذرواژهٔ اجباری**: حساب تازه با `must_change_password` ساخته می‌شود؛ تا
  تعویض گذرواژه، هر `dispatch` با کد `password_change_required` رد می‌شود.
- **ذخیره‌سازی گذرواژه**: PBKDF2-HMAC-SHA256 با ۱۲۰٬۰۰۰ دور، نمک تصادفی،
  مقایسهٔ زمان‌ثابت. گذرواژهٔ اولیه هرگز ذخیره یا ثبت نمی‌شود.
- **نشست‌ها**: توکن تصادفی ۲۵۶ بیتی در کوکی `HttpOnly; SameSite=Strict`؛
  روی دیسک فقط هش SHA-256 ذخیره می‌شود. تعویض گذرواژه و بازنشانی مدیر همهٔ
  نشست‌های قبلی را باطل می‌کند.
- **CSRF**: هر درخواست تغییردهنده با کوکی، هدر `X-LB-CSRF` می‌خواهد.
- **محدودیت نرخ**: ورود ۸ تلاش در ۵ دقیقه برای هر IP، ارسال ۳۰ درخواست در
  دقیقه برای هر کاربر، حداکثر ۳ اجرای هم‌زمان برای هر حساب.
- **سخت‌سازی HTTP**: CSP سخت‌گیرانه (بدون اسکریپت درون‌خطی)، `nosniff`،
  `Referrer-Policy`، `Cross-Origin-Opener-Policy`، فایل‌های UI داخل باینری.
- **بدون وابستگی بیرونی**: هیچ crate ثالثی وجود ندارد، بنابراین سطح حملهٔ
  زنجیرهٔ تأمین صفر است. TLS از کتابخانهٔ سیستم (با `dlopen`) استفاده می‌کند.
- **گیت حریم داده**: پیش از هر فراخوانی مدل، متن بازبینی و ناشناس می‌شود (نام،
  سازمان، رایانامه، تلفن، کد ملی، شبا، شمارهٔ پرونده، نشانی) و پاسخ مدل داخل
  همین فرایند به مقدار واقعی برگردانده می‌شود؛ حتی در جریان SSE. سطح‌ها:
  `off`/`balanced`/`strict`/`enforce`، با بازنویسی برای هر ایجنت و هر زیرایجنت.
  در سابقه فقط شمارش می‌ماند، نه مقدار.
- **کلیدها و هویت**: کلیدها می‌توانند در `secrets/keys.json` (git-ignored) یا داخل
  باینریِ یک استقرار خصوصی باشند؛ نام مدل هرگز به کاربر نمی‌رسد — پرسش «کی هستی؟»
  با متن ثابت پاسخ می‌گیرد، پاسخ‌ها فیلتر می‌شوند و برای حساب غیرمدیر فیلدهای مدل
  از API حذف می‌شوند.
- **نردبان رایگان**: فهرست گزیدهٔ ارائه‌دهنده‌های رایگان سازگار با OpenAI (از
  پروژهٔ Free-LLM، MIT) در خود کد؛ هر کلیدی که در محیط باشد وارد نردبان می‌شود،
  کار سبک اول رایگان اجرا می‌شود، با سهمیهٔ روزانه به ردهٔ پولی می‌رسد و هر
  فراخوانی نام ارائه‌دهنده‌اش را در رکورد می‌گذارد.
- **کتابخانهٔ قالب نسخه‌دار**: هر ذخیره یک نسخهٔ تغییرناپذیر است؛ مقایسهٔ
  بندبه‌بند (افزوده/حذف‌شده/تغییر‌یافته با درصد شباهت) بر پایهٔ شمارهٔ بند، و
  گیت «هیچ بند بی‌شماره» پیش از ذخیره.
- **بازبینی سند پیوست**: پیش از استدلال، سند شمارش می‌شود — بندهای شماره‌دار،
  بندهای بی‌شماره، بخش‌های استاندارد غایب، و جدول واقعیت‌ها (تاریخ/مبلغ/مدت/
  درصد) با شمارهٔ بند و گاه‌نگاری مرتب. همه محلی و قطعی.
- **غربالگری ممنوعیت محلی**: فهرست CSV (`LB_WATCHLIST`) در همان فرایند روی
  درخواست و پیوست‌ها اجرا می‌شود؛ نتیجهٔ قرمز/زرد/سبز با امتیاز و دلیل در
  پاسخ و رکورد می‌آید و هیچ نامی برای غربالگری از سرور بیرون نمی‌رود.
- **حافظهٔ خودنویس**: وقتی راستی‌آزمایی استناد ایرادی پیدا کند، موتور یک قاعدهٔ
  پیشنهادی می‌سازد که تا تأیید مدیر اعمال نمی‌شود؛ قواعد بی‌استفاده پس از یک
  سال از پرامپت کنار می‌روند.
- **بازبینی استناد**: هر `[n]` در پاسخ نهایی با منابع بازیابی‌شده تطبیق داده
  می‌شود؛ استناد بی‌منبع حذف و بند بدون هم‌پوشانی واژگانی با منبع در
  `limitations` گزارش می‌شود.

جزئیات بیشتر: [`docs/SECURITY.md`](docs/SECURITY.md).

## داده‌ها روی دیسک

```
data/
├── users.json                 حساب‌ها (هش گذرواژه، نقش، ایجنت‌ها، سقف مصرف)
├── sessions.json              هش نشست‌ها + زمان انقضا
├── usage.json                 شمارندهٔ ماهانهٔ توکن و درخواست هر حساب
├── executions/YYYY-MM/*.json  رکورد کامل هر اجرا
├── audit/YYYY-MM.jsonl        ردپای حسابرسی (ورود، ساخت حساب، بازنشانی، ارسال)
└── knowledge/**/*.md|txt      پیکرهٔ دانش
```

همهٔ نوشتن‌ها اتمی‌اند (فایل موقت + `rename`). هیچ پایگاه‌داده‌ای لازم نیست؛
پشتیبان‌گیری یعنی کپی همین دایرکتوری.

## کتابخانهٔ دانش

هر فایل `*.md` یا `*.txt` زیر `LB_KNOWLEDGE_DIR` در زمان راه‌اندازی با BM25
نمایه می‌شود؛ نتایج با ارجاع به سند و عنوان در پاسخ‌ها استناد می‌شوند و در
رابط کاربری زیر هر پاسخ فهرست می‌شوند. اگر پیکره خالی باشد، سامانه این را
به‌صورت «محدودیت» در پاسخ اعلام می‌کند و هرگز استناد جعلی نمی‌سازد.

قالب پیشنهادی و نکات کیفیت: [`docs/KNOWLEDGE.md`](docs/KNOWLEDGE.md).

## رابط کاربری

یک SPA تک‌صفحه‌ای دوزبانه (فارسی/انگلیسی با جهت‌دهی RTL/LTR)، بدون هیچ
فریم‌ورک یا CDN؛ سه فایل `index.html`، `styles.css` و `app.js` داخل باینری
جاسازی شده‌اند. ویژگی‌ها:

- ورود، تغییر اجباری گذرواژه، خروج.
- ریل ایجنت‌ها با آیکون، رنگ و کارت اختصاصی هر ایجنت؛ فقط ایجنت‌های مجاز.
- گفت‌وگو با پشتیبانی از پیوست فایل متنی و متن طولانی.
- ستون زندهٔ اجرا: گراف همکاری ایجنت‌ها با انیمیشن، مراحل «در حال اندیشیدن»،
  جریان رویدادها، فهرست منابع، و شمارندهٔ مصرف همان اجرا.
- تاریخچهٔ اجراها با بارگذاری مجدد کامل رکورد (شامل گراف).
- پنل مدیر: نمای کلی، کاربران (ساخت/ویرایش/فعال‌سازی/بازنشانی گذرواژه)،
  مصرف و سقف، و ردپای حسابرسی.

## تست و کیفیت

```bash
cargo test                 # ۷۴ تست
cargo test --release
cargo test -p lb-net --test tls_live -- --ignored   # دو تست زندهٔ HTTPS
```

| بسته | تست |
|---|---|
| `lb-json` | ۶ |
| `lb-crypto` | ۷ |
| `lb-net` | ۱۰ واحد + ۸ سرتاسری (+۲ زندهٔ اختیاری) |
| `lb-store` | ۷ |
| `lb-brain` | ۲۲ |
| `lb-api` | ۹ واحد + ۵ سرتاسری (کل چرخهٔ HTTP با مدل ماک) |

تست‌های سرتاسری `lb-api` واقعاً سرور را بالا می‌آورند، وارد می‌شوند، گذرواژه را
عوض می‌کنند، درخواست حقوقی و بی‌ربط می‌فرستند، SSE را می‌خوانند، حساب
می‌سازند، سقف می‌گذارند و ردپای حسابرسی را بررسی می‌کنند.

## ساختار مخزن

```
Cargo.toml                 workspace، پروفایل release (LTO, strip)
crates/lb-json             JSON ترتیبی
crates/lb-crypto           هش، HMAC، PBKDF2، توکن
crates/lb-net              HTTP/1.1 سرور و کلاینت، SSE، TLS
crates/lb-store            ذخیره‌سازی فایل‌محور و شمارندهٔ مصرف
crates/lb-brain            کاتالوگ، دامنه، مسیریاب، ایجنت‌ها، دانش، موتور
crates/lb-api              API، احراز هویت، و فایل‌های رابط کاربری
crates/legalbrain          باینری و خط فرمان
docs/                      معماری، API، امنیت، عملیات، دانش
```

---

## English summary

Legal Brain 2.0 is a legal multi-agent desk written entirely in Rust with **zero
third-party crates**. One 1.4 MB binary serves the API and the bilingual (fa/en)
SPA, runs the orchestration engine, and stores everything in plain JSON files.

- **A command structure, not a chatbot**: JEV routes and plans, four specialist
  branches work in parallel (deep research, due diligence, contract
  intelligence, compliance), the Final Orchestrator is always last. Two support
  agents (litigation, web research) sit beside the branches.
- **Twenty-four sub-agents in four waves** (7 / 6 / 7 / 4): waves run in order
  (ingest → analyse → stress-test → gate) and members of a wave run together.
  Each sub-agent reports `claim | authority | binding|persuasive|advisory |
  confidence` and is drawn as a live, clickable node under its branch.
- **A four-stage Final Orchestrator**: conflict resolution with a bounded
  re-dispatch (max two cycles), citation/repeal checks, executive synthesis with
  an optional lawyer sign-off gate, and a bilingual publisher that writes a real
  `.docx` with tracked changes (PDF through LibreOffice when installed).
- **Free/paid model routing**: a pool of `free`, `standard` and `premium` slots.
  Light work (router, scope gate, all sub-agents) stays free, specialists use
  standard, synthesis and "deep mode" escalate to premium, and every chain falls
  back to the next tier when an endpoint fails. Cost per tier is metered per run.
- **Privacy gate**: every payload is audited and anonymised before it reaches a
  model endpoint — names, organisations, emails, phones, national IDs, IBANs,
  case numbers and addresses — and the answer is re-identified inside the
  process, including the streamed deltas. Levels `off`/`balanced`/`strict`/
  `enforce`, overridable per agent and per sub-agent; only counts are recorded.
- **Keys and identity**: keys can live in a git-ignored `secrets/keys.json` or be
  compiled into a private build; a model name never reaches a user — "who are
  you?" is answered from a fixed text, answers are filtered, and non-admin
  accounts do not receive the model fields at all.
- **Free ladder**: a curated catalogue of OpenAI-compatible free providers
  (from the Free-LLM project, MIT) ships in the binary; any key present in the
  environment joins the ladder, light work runs free first, a daily allowance
  moves the desk to the paid tier, and every call records who answered.
- **Versioned template library**: every save is an immutable revision; a
  clause-by-clause diff (added / removed / changed, with similarity) matched by
  clause number, and an unnumbered-clause gate before saving.
- **Attachment audit**: before any reasoning the document is measured —
  numbered clauses, unnumbered clause-like paragraphs, missing standard
  sections, and a facts table (date/amount/duration/percent) with the clause it
  came from, plus an ordered chronology. Deterministic and local.
- **Local watchlist screening**: a CSV list (`LB_WATCHLIST`) is matched against
  every request and attachment inside the process — Persian/Arabic folding,
  name-part reordering, bigram scoring — and the red/yellow/green verdict with
  its score and reason lands in the answer and the record.
- **Self-drafting memory**: a rejected citation or a weakly supported paragraph
  becomes a *proposed* rule that is never injected until an administrator
  approves it; rules unused for a year are dropped from prompts.
- **Citation verification**: every `[n]` in the final answer is matched against
  the retrieved record; invented markers are removed and weakly supported
  paragraphs are reported in `limitations`.
- **Agent memory**: a user's correction under any answer becomes a lesson for
  that agent (or for one sub-agent, `agent/sub`) and is injected on later runs,
  inside a character budget; administrators can publish house rules for all.
- **Legal scope gate**: off-topic work is refused locally, before any model call.
- **Multi-user with roles**: an administrator creates accounts and decides which
  agents each account may use; every account must change its password at first
  sign-in; the administrator can reset passwords and revoke sessions.
- **Usage accounting and throttling**: monthly token/request meters per account,
  visible to both the user and the administrator, with hard quota enforcement.
- **Live collaboration visualisation**: the orchestration tree (router → agents
  → sub-agents → synthesis) is drawn and animated over SSE; clicking any node
  opens its THOUGHT PROCESS panel with the reasoning timeline, report, memory and
  model/cost details.
- **Removed** (per decision): the contract management system (wizard, archive,
  lifecycle, portfolio), all dashboards/reports, and the previous Go/Python/
  React stack.

Quick start: `cargo build --release && ./target/release/legalbrain serve`, then
open <http://localhost:8080> and sign in with the printed bootstrap password.

More: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) ·
[`docs/REQUIREMENTS.md`](docs/REQUIREMENTS.md) · [`docs/API.md`](docs/API.md) · [`docs/SECURITY.md`](docs/SECURITY.md) ·
[`docs/OPERATIONS.md`](docs/OPERATIONS.md) · [`docs/KNOWLEDGE.md`](docs/KNOWLEDGE.md)
