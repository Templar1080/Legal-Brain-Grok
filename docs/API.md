# API

همهٔ مسیرها زیر یک دامنه‌اند. بدنه‌ها JSON با `Content-Type: application/json`
هستند و پاسخ‌های خطا همیشه یک پوشش یکسان دارند:

```json
{ "error": { "code": "invalid_credentials",
             "message": "…", "message_fa": "…" } }
```

`code` پایدار و برای منطق برنامه است؛ `message`/`message_fa` برای نمایش.

## احراز هویت

- ورود کوکی `lb_session` می‌دهد: `HttpOnly; SameSite=Strict; Path=/`، به‌طور
  پیش‌فرض ۱۲ ساعت.
- کلاینت‌های غیرمرورگری می‌توانند هدر `Authorization: Bearer <token>` بفرستند
  (یا `Cookie: lb_session=…`). برای دریافت توکن در پاسخ ورود، هدر
  `x-lb-api-client: 1` را بفرستید؛ در آن حالت فیلد `token` هم در بدنه می‌آید و
  نیازی به هدر `X-LB-CSRF` نیست.
- هر درخواست تغییردهنده (POST/PATCH/DELETE) که با کوکی احراز هویت شود باید
  هدر `X-LB-CSRF: 1` داشته باشد.

| متد | مسیر | توضیح |
|---|---|---|
| POST | `/api/auth/login` | `{username, password}` → `{user, must_change_password, token?}` |
| POST | `/api/auth/logout` | نشست جاری را باطل می‌کند |
| GET | `/api/me` | کاربر، ایجنت‌های مجاز، سقف‌ها، وضعیت سامانه |
| POST | `/api/auth/change-password` | `{current_password, new_password}` |

قواعد:

- ورود ناموفق همیشه `401 invalid_credentials` است (بدون افشای وجود حساب).
- پس از ۸ تلاش ناموفق از یک IP در ۵ دقیقه: `429 too_many_attempts`.
- گذرواژه باید ≥ ۱۲ نویسه و بدون الگوی ضعیف باشد، وگرنه `422 weak_password`.
- تا وقتی `must_change_password` درست است، `POST /api/dispatch` با
  `403 password_change_required` رد می‌شود.

### نمونه

```bash
curl -c jar -H 'Content-Type: application/json' -H 'X-LB-CSRF: 1' \
  -d '{"username":"admin","password":"…"}' http://localhost:8080/api/auth/login
```

## ایجنت‌ها و اجرا

| متد | مسیر | توضیح |
|---|---|---|
| GET | `/api/agents` | فقط ایجنت‌های مجاز این کاربر، با مشخصات کامل |
| POST | `/api/dispatch` | ارسال درخواست → `202 {execution_id, stream_url}` |
| GET | `/api/executions?limit=20` | تاریخچهٔ اجراهای همین کاربر |
| GET | `/api/executions/{id}` | رکورد کامل اجرا |
| GET | `/api/executions/{id}/stream` | جریان SSE |
| POST | `/api/executions/{id}/cancel` | توقف اجرا |
| POST | `/api/executions/{id}/gate` | پاسخ به دروازهٔ انسانی (`gate`: ۱ یا ۲، `decision`: `approve`/`reject`) |
| GET | `/api/executions/{id}/export.docx` | یادداشت اجرایی به‌صورت Word دوزبانه |
| GET | `/api/executions/{id}/export.pdf` | همان سند با تبدیل LibreOffice؛ اگر نصب نباشد `501 pdf_converter_missing` |
| GET | `/api/usage` | مصرف ماهانهٔ خودم + سقف، به تفکیک ردهٔ مدل |
| POST | `/api/executions/{id}/feedback` | ثبت اصلاح کاربر برای یک ایجنت (درس) |
| GET | `/api/memory` | درس‌هایی که روی ایجنت‌های همین کاربر اعمال می‌شوند |
| DELETE | `/api/memory/{id}` | حذف درس خودم (مدیر: هر درس) |

بدنهٔ `dispatch`:

```json
{
  "request": "بند فسخ قرارداد اجاره را بررسی کن",
  "agents": ["contract", "compliance"],      // اختیاری، انتخاب صریح
  "language": "fa",                          // اختیاری، پیش‌فرض تشخیصی
  "deep": false,                             // اختیاری: حالت عمیق (قوی‌ترین مدل)
  "attachments": [{"name": "lease.txt", "text": "…"}]   // اختیاری، حداکثر ۵
}
```

پاسخ `202` شامل `execution_id` و `stream_url` است. با `"deep": true` همهٔ
ایجنت‌های تخصصی به ردهٔ `deep` (پرمیوم در صورت وجود) ارتقا می‌یابند.

محدودیت‌ها: متن درخواست ≤ ۲۴٬۰۰۰ نویسه، هر پیوست ≤ ۲ مگابایت و مجموع
بودجهٔ متن پیوست‌ها ≤ ۴۸٬۰۰۰ نویسه، ۳۰ درخواست در دقیقه، ۳ اجرای هم‌زمان.
اگر ایجنتی در `agents` نباشد یا به کاربر تعلق نداشته باشد، اجرا با وضعیت
`UNAUTHORIZED` ثبت می‌شود.

### بازبینی سند پیوست

اگر پیوست متنی داشته باشد، پیش از هر فراخوانی مدل یک بازبینی محلی روی متن انجام
می‌شود و نتیجه در `document_audit` رکورد می‌آید:

```json
"document_audit": {
  "clauses": 3, "unnumbered": 1,
  "unnumbered_samples": ["بند بدون شماره دربارهٔ محرمانگی …"],
  "missing": [{"fa":"سقف مسئولیت","en":"limitation of liability"}],
  "facts": [
    {"kind":"date","value":"1403/05/12","clause":"ماده ۹","context":"…"},
    {"kind":"amount","value":"500,000,000 ریال","clause":"ماده ۹","context":"…"}
  ],
  "chronology": [{"date":"1403/05/12","clause":"ماده ۹","context":"…"}],
  "chars": 412
}
```

- `clauses`: بندهایی که شمارهٔ صریح دارند (`ماده ۹`، `بند ۴`، `Article 12`، `3.`).
- `unnumbered`: پاراگراف‌هایی که مثل بند شروع می‌شوند اما شماره ندارند (گیت
  «هیچ بند بی‌شماره»).
- `missing`: بخش‌های استانداردی که در متن پیدا نشد (طرفین، موضوع، مدت، مبلغ،
  محرمانگی، فسخ، سقف مسئولیت، قانون حاکم، اخطارها).
- `facts` و `chronology`: تاریخ‌ها، مبلغ‌ها، مدت‌ها و درصدها با بند مربوط، و
  گاه‌نگاری مرتب تاریخ‌ها.

همین موارد به‌صورت `notices` در پاسخ هم می‌آیند و بلوک `DOCUMENT AUDIT` به
زمینهٔ ایجنت‌ها اضافه می‌شود تا دربارهٔ بندی که وجود ندارد ادعا نکنند.

### هویت و پنهان‌سازی مدل

- درخواستی که هویت را بپرسد (`کی هستی`، `چه مدلی`، `who are you`، `which model`)
  با `status: "COMPLETED"` و `identity: true` برمی‌گردد؛ `final_answer` متن ثابت
  است و هیچ فراخوانی مدلی انجام نشده (`usage.total_tokens == 0`).
- برای حساب غیرمدیر، رکورد اجرا و `/api/me` فیلدهای `model`, `provider`,
  `served_by`, `base_url` را ندارند (در جریان SSE هم حذف می‌شوند).

### نردبان رایگان در `/api/me` و `/api/admin/overview`

```json
"free": {
  "policy": "prefer",
  "budget": {"limit":200,"used":3,"remaining":197,"exhausted":false,"unlimited":false,"day":20785},
  "providers": [{"provider":"groq-cloud","name":"Groq","model":"…","base_url":"…",
                 "rate_limit":"30 RPM","anonymous":false}],
  "source": "https://github.com/nejib1/Free-LLM"
}
```

کلیدها هرگز در پاسخ نیستند. گره‌های درخت اجرا `tier`, `provider` و `served_by`
(`free:groq-cloud`) دارند.

### کتابخانهٔ قالب‌ها (نسخه‌دار)

| متد و مسیر | کار |
|---|---|
| `GET /api/templates` | فهرست؛ هر قالب با `version`, `versions`, `clauses`, `unnumbered`, `missing`, `applied` |
| `POST /api/templates` | `{name, text, note?, kind?, force?}` → ۲۰۱؛ نام تکراری ۴۰۹ |
| `GET /api/templates/{id}` | همهٔ نسخه‌ها، هر کدام با `clause_list`, `missing`, `text` |
| `POST /api/templates/{id}/versions` | نسخهٔ تازه و تغییرناپذیر؛ متن یکسان ۴۰۹ `unchanged_version` |
| `GET /api/templates/{id}/diff?a=1&b=2` | مقایسهٔ بندبه‌بند (`a` پیش‌فرض `b-1`) |
| `DELETE /api/templates/{id}` | حذف؛ فقط نویسنده یا مدیر |

**گیت «بند بی‌شماره»**: اگر متنی پاراگرافی داشته باشد که مثل بند شروع می‌شود و
شماره ندارد، ذخیره با ۴۰۰ و `error: "unnumbered_clauses"` رد می‌شود و
`unnumbered_samples` متنِ همان بندها را برمی‌گرداند. `force: true` آن را می‌پذیرد و
در ممیزی با `forced: true` ثبت می‌شود.

پاسخ diff:

```json
{
  "from": 1, "to": 2, "summary": "1 +, 1 -, 1 ~",
  "added":   [{"number":"۴","title":"فسخ"}],
  "removed": [{"number":"۲","title":"موضوع"}],
  "changed": [{"number":"۱","before":"…","after":"…","similarity":88}],
  "unchanged": 0
}
```

بندها **بر اساس شماره** تطبیق داده می‌شوند، نه ترتیب؛ پس جابه‌جایی یا
شماره‌گذاری دوباره به‌صورت حذف + افزودن دیده می‌شود و هرگز پنهان نمی‌ماند.
رقم فارسی و لاتین یک شماره شمرده می‌شوند (`ماده ۹` = `ماده 9`).

در `POST /api/dispatch` می‌توان `template_id` (و اختیاری `template_version`) داد:
نسخهٔ جاری مثل یک پیوست ضمیمه می‌شود، همان بازبینی محلی روی آن اجرا می‌شود و
شمارندهٔ `applied` بالا می‌رود. قالب هم مثل پیوست شمرده می‌شود (سقف ۵ مورد).

### حریم داده

هر پاسخ `/api/me` سیاست گیت را برمی‌گرداند (فقط خواندنی؛ از محیط می‌آید):

```json
"privacy": { "mode": "balanced", "mode_fa": "متعادل", "configured": true,
             "levels": { "router": "strict", "sub_agents": "strict",
                         "agents": "balanced", "synthesis": "balanced" },
             "overrides": [{"agent": "compliance", "level": "enforce"}] }
```

در رکورد اجرا، هر گرهٔ درخت یک `privacy` دارد (شمارش، بدون مقدار) و ریشه جمع
کل اجرا را در `privacy.totals` نگه می‌دارد:

```json
"privacy": { "mode": "balanced",
  "totals": { "calls": 5, "total": 12, "chars_in": 8100, "chars_out": 7964,
              "categories": [{"category":"person","count":4},{"category":"email","count":3}],
              "blocked": [] } }
```

اگر گیت یک فراخوانی را متوقف کند (`enforce` + کلید/گذرواژه)، آن گره `FAILED`
می‌شود، `privacy.totals.blocked` شامل `"secret_detected"` است و متن به مدل
نمی‌رود.

همچنین هر اجرا خروجی بازبینی استناد را در `verification` دارد:
`{found, removed, weak, removed_numbers, sources}`. استنادهایی که به منبع
بازیابی‌شده اشاره نمی‌کنند از پاسخ حذف می‌شوند و بندهایی که با متن منبع
هم‌پوشانی واژگانی ندارند در `limitations` گزارش می‌شوند.

### حافظه و بازخورد

```json
POST /api/executions/exec_…/feedback
{ "agent": "contract",                       // اختیاری؛ پیش‌فرض ایجنت اصلی اجرا
  "sub_agent": "clause_analyst",              // اختیاری: درس فقط برای این زیرایجنت
  "correction": "همیشه مدت اخطار را با شمارهٔ بند نقل کن.",
  "corrected_answer": "…" }                  // اختیاری
```

پاسخ `201`:

```json
{ "lesson": { "id":"lsn_…", "agent":"contract/clause_analyst", "agent_id":"contract",
              "sub_agent":"clause_analyst", "text":"…", "scope":"user",
              "source":"user", "uses":0, "label_fa":"هوش قرارداد › نقشه‌بردار بندها",
              "icon":"map", "mine":true, "global":false },
  "agent": "contract", "memory_key": "contract/clause_analyst" }
```

خطاها: `422 correction_too_short` (کمتر از ۸ نویسه)، `422 correction_too_long`
(بیش از ۲۰۰۰ نویسه)، `422 unknown_agent`، `422 unknown_sub_agent`
(زیرایجنت متعلق به آن ایجنت نیست)، `403 agent_not_allowed`.

هر درس یک `status` دارد: `active` (اعمال می‌شود) یا `proposed` (پیش‌نویس
سامانه، در انتظار تأیید مدیر). وقتی راستی‌آزمایی استناد، استناد بی‌منبع یا بند
بدون پشتیبانی پیدا کند، موتور یک قاعدهٔ پیشنهادی برای همان ایجنت می‌سازد؛ این
قاعده تا تأیید مدیر **به هیچ پرامپتی تزریق نمی‌شود** و در `GET /api/memory`
دیده نمی‌شود.

```bash
GET  /api/admin/memory?status=proposed           # فقط پیش‌نویس‌ها
PATCH /api/admin/memory/{id}  {"status":"active"} # تأیید (یا proposed برای برگشت)
```

درس‌های یک زیرایجنت (`agent/sub`) فقط در پرامپت همان زیرایجنت تزریق می‌شوند؛
پس اصلاح «نقشه‌بردار بندها» بقیهٔ تیم را تغییر نمی‌دهد. ترتیب تزریق: قواعد
سازمانی، پرکاربردترین، تازه‌ترین؛ سقف تعداد `LB_MAX_LESSONS` و سقف نویسه
`LB_MAX_LESSON_CHARS` است.

درس‌ها به دو شکل‌اند: `scope: "user"` (فقط صاحب درس) و `scope: "global"`
(قاعدهٔ سازمانی، برای همهٔ کاربران آن ایجنت). خواندن درس‌ها همیشه بر اساس
دسترسی به ایجنت فیلتر می‌شود؛ کاربر درس ایجنتی را که ندارد نمی‌بیند.

### جریان SSE

```
event: snapshot
data: { …رکورد کامل… }

: keep-alive

event: done
data: { …رکورد نهایی… }
```

```bash
curl -N -b jar -H 'Accept: text/event-stream' \
  http://localhost:8080/api/executions/exec_.../stream
```

## مدیریت (نقش `admin`)

| متد | مسیر | توضیح |
|---|---|---|
| GET | `/api/admin/overview` | شمار حساب‌ها، مصرف ماه، اجراهای امروز، وضعیت مدل |
| GET | `/api/admin/users` | فهرست حساب‌ها با مصرف و سقف، و کاتالوگ کامل ایجنت‌ها |
| POST | `/api/admin/users` | ساخت حساب |
| PATCH | `/api/admin/users/{id}` | ویرایش نام، نقش، ایجنت‌ها، سقف، فعال/غیرفعال |
| POST | `/api/admin/users/{id}/password` | بازنشانی گذرواژه (یک‌بار در پاسخ) |
| POST | `/api/admin/users/{id}/revoke-sessions` | باطل کردن همهٔ نشست‌ها |
| GET | `/api/admin/memory` | همهٔ درس‌ها (`owner_name` هم می‌آید) |
| POST | `/api/admin/memory` | ساخت قاعدهٔ سازمانی `{agent, text, scope?}` |
| PATCH | `/api/admin/memory/{id}` | تغییر متن، `scope` یا `active` |
| DELETE | `/api/admin/memory/{id}` | حذف درس |
| GET | `/api/admin/usage` | مصرف تفصیلی همهٔ حساب‌ها |
| GET | `/api/admin/audit?limit=150` | ردپای حسابرسی |

ساخت حساب:

```json
{
  "username": "sara",
  "display_name": "سارا محمدی",
  "role": "member",
  "agents": ["research", "contract"],
  "quota": { "monthly_tokens": 500000, "monthly_requests": 300 }
}
```

پاسخ `201` شامل `initial_password` است که فقط همان یک بار برمی‌گردد:

```json
{ "user": { "id": "usr_…", "must_change_password": true, … },
  "initial_password": "Xk9-…" }
```

قواعد ایمنی:

- نام کاربری ۳ تا ۳۲ نویسه از `a-zA-Z0-9._-`؛ تکراری → `409`.
- `monthly_tokens`/`monthly_requests` برابر ۰ یعنی «بی‌نهایت».
- آخرین مدیر فعال را نمی‌توان غیرفعال، تنزل یا حذف کرد.
- هیچ پاسخی `password_hash` را برنمی‌گرداند.
- هر عمل مدیریتی در ردپای حسابرسی ثبت می‌شود.

### چهار مرحلهٔ هماهنگ‌کننده در رکورد

هر رکورد اجرا فیلد `stages` دارد که همان چهار مرحلهٔ پایانی را می‌گوید:

```json
[
  {"id":"conflict","status":"COMPLETED","detail":"تعارضی یافت نشد"},
  {"id":"citation","status":"COMPLETED","detail":"۶ منبع · ۴ نشانهٔ استناد"},
  {"id":"synthesis","status":"COMPLETED","detail":"۲ شاخه تلفیق شد"},
  {"id":"publish","status":"COMPLETED","detail":"docx · ۱۲۱۰۴ بایت"}
]
```

و `conflicts[]` (بلیت‌های تعارض با `resolution` و `cycle`)، `redispatch_cycles`
(صفر تا ۲)، `repeal_flags[]` (منبعی که نشانهٔ نسخ/اصلاح دارد)، `gates[]`
(وضعیت دروازه‌ها) و `publisher` (`formats`، `rtl`، `filename`،
`pdf_unavailable`) هم در همان رکورد برمی‌گردند.

نمونهٔ پاسخ دروازه:

```json
POST /api/executions/exec_…/gate
{"gate": 2, "decision": "approve", "note": "با اصلاح بند ۴ موافقم"}
```

اگر اجرا در انتظار آن دروازه نباشد: `409 no_pending_gate`. اگر دروازه یا
تصمیم نامعتبر باشد: `400`. هر تصمیم با نام کاربر در `audit` ثبت می‌شود.

## سلامت

| متد | مسیر | توضیح |
|---|---|---|
| GET | `/healthz` | `{"status":"ok","version":"2.0.0"}` |
| GET | `/readyz` | وضعیت مدل، TLS، تعداد اسناد دانش و یادداشت‌ها |

`/readyz` برای probeهای استقرار است و احراز هویت ندارد؛ هیچ داده‌ای از
حساب‌ها لو نمی‌دهد.

## وضعیت‌های اجرا

| وضعیت | معنا |
|---|---|
| `PENDING` | ثبت شد، در صف |
| `RUNNING` | ایجنت‌ها در حال کار |
| `COMPLETED` | همهٔ مراحل موفق |
| `PARTIAL` | پاسخ آماده است ولی بخشی از کار شکست خورد |
| `FAILED` | هیچ خروجی معتبری تولید نشد |
| `REFUSED` | درخواست بیرون از دامنهٔ کار حقوقی بود |
| `AWAITING_APPROVAL` | روی دروازهٔ انسانی ایستاده (۱: معامله‌شکن، ۲: امضای وکیل) |
| `CANCELLED` | کاربر متوقف کرد |
| `UNAUTHORIZED` | ایجنت درخواستی مجاز نبود، یا هیچ ایجنتی به این حساب داده نشده |
| `REPLY` | پاسخ مستقیم بدون ایجنت (مثلاً سلام) |
