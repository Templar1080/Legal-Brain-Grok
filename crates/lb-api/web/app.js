/* ==========================================================================
   Legal Brain — interface logic
   No frameworks, no build step, no third-party scripts. The server is the only
   source of truth: every state shown here came from an API response or an SSE
   snapshot.
   ========================================================================== */

(() => {
  "use strict";

  // ---------------------------------------------------------------- helpers
  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

  const state = {
    lang: localStorage.getItem("lb.lang") || "fa",
    me: null,
    agents: [],
    selection: [],
    attachments: [],
    view: "chat",
    currentExecution: null,
    stream: null,
    lastRecord: null,
    adminTab: "overview",
    deep: localStorage.getItem("lb.deep") === "1",
    selectedNode: null,
    nodeTab: "thoughts",
    review: null,
    memory: [],
    templates: [],
    templateDetail: null,
    templateId: null,
    adminUsers: [],
    adminCatalog: [],
    busy: false,
    historyLoaded: false,
    showLoops: false,
  };

  // The four scenarios the desk is demonstrated with. Each one is a real legal
  // task phrased the way a corporate legal department would phrase it, and each
  // one names the branches it should light up.
  const SCENARIOS = [
    {
      id: "overview",
      icon: "layers",
      agents: ["research", "due_diligence", "contract", "compliance"],
      label_fa: "نمای کامل معماری",
      label_en: "Full architecture",
      text_fa:
        "یک قرارداد اجارهٔ تجاری با شرط فسخ یک‌طرفه و شرط داوری در اختیار داریم. همهٔ شاخه‌ها را روی همین پرونده اجرا کن: پژوهش حقوقی مستند، بررسی دقیق اسناد، بازبینی بند‌به‌بند و انطباق مقرراتی؛ اختلاف نظر شاخه‌ها را صریح مشخص کن و یادداشت اجرایی بده.",
      text_en:
        "We hold a commercial lease with a one-sided termination clause and an arbitration clause. Run every branch on this file: sourced research, document due diligence, clause-by-clause review and regulatory compliance; name any cross-branch disagreement and produce an executive memo.",
    },
    {
      id: "contract",
      icon: "scroll",
      agents: ["contract", "due_diligence", "compliance"],
      label_fa: "بازبینی قرارداد تجاری و بررسی طرف مقابل",
      label_en: "Commercial contract & counterparty",
      text_fa:
        "این قرارداد تأمین کالا را برای امضا بازبینی کن: شروط فسخ، وجه التزام، محدودیت مسئولیت و مرجع حل اختلاف را نقد کن، وضعیت ثبت و مجوزهای طرف مقابل را بررسی کن، و اگر بندی معامله‌شکن است صریح بگو.",
      text_en:
        "Review this supply agreement before signature: critique termination, penalty, limitation of liability and dispute resolution; check the counterparty's registration and licences; say plainly if any clause is a deal-breaker.",
    },
    {
      id: "tazirat",
      icon: "gavel",
      agents: ["compliance", "litigation", "research"],
      label_fa: "دفاع در دعوای تعزیرات و مقرراتی",
      label_en: "Tazirat & regulatory defence",
      text_fa:
        "برای پروندهٔ تعزیرات سازمانی، خط دفاعی بساز: مستندات قانونی و رویهٔ قضایی را استخراج کن، ریسک تحریم و پول‌شویی را بسنج، و دفاعیهٔ مرحله‌بندی‌شده با استناد به مواد و تنقیح آن‌ها بنویس.",
      text_en:
        "Build the defence for a corporate Tazirat case: extract the statutory basis and the case law, weigh sanctions and AML exposure, and write a staged defence brief that cites articles and their repeal status.",
    },
    {
      id: "ma",
      icon: "folder",
      agents: ["due_diligence", "contract", "compliance", "research"],
      label_fa: "بررسی دقیق شرکتی (M&A)",
      label_en: "M&A corporate due diligence",
      text_fa:
        "برای خرید سهام یک شرکت، بررسی دقیق انجام بده: اسناد ثبتی و مالکیت، قراردادهای کلیدی، بدهی مالیاتی و بیمه‌ای، مجوزهای صنعتی و ریسک تحریم؛ سپس ریسک‌ها را اولویت‌بندی کن و وضعیت معامله را روشن کن.",
      text_en:
        "Run due diligence for a share purchase: registration and ownership records, key contracts, tax and social-insurance arrears, industrial licences and sanctions exposure; then rank the risks and state whether the deal can proceed.",
    },
  ];

  const ERRORS = {
    fa: {
      network: "ارتباط با سرور برقرار نشد.",
      generic: "خطایی رخ داد.",
      copied: "کپی شد.",
    },
    en: {
      network: "Could not reach the server.",
      generic: "Something went wrong.",
      copied: "Copied.",
    },
  };
  const t = (key) => (ERRORS[state.lang] && ERRORS[state.lang][key]) || key;

  const STR = {
    fa: {
      signIn: "ورود",
      signingIn: "در حال ورود…",
      changePassword: "تغییر گذرواژه",
      newPassword: "گذرواژهٔ جدید",
      confirmPassword: "تکرار گذرواژهٔ جدید",
      currentPassword: "گذرواژهٔ کنونی",
      forcedTitle: "تغییر گذرواژهٔ اجباری",
      forcedNote:
        "این نخستین ورود شما (یا گذرواژهٔ بازنشانی‌شده) است. پیش از استفاده از میز کار، گذرواژهٔ تازه‌ای انتخاب کنید.",
      passwordRules: "دست‌کم ۱۲ نویسه، ترکیبی از حروف و رقم یا نماد.",
      save: "ذخیره",
      cancel: "انصراف",
      close: "بستن",
      send: "ارسال",
      placeholder:
        "پرسش حقوقی خود را بنویسید؛ می‌توانید متن قرارداد یا سند را هم بچسبانید…",
      you: "شما",
      desk: "میز کار",
      agents: "ایجنت‌ها",
      autoRoute: "مسیریابی خودکار",
      autoRouteHint: "ایجنت مناسب به‌صورت خودکار انتخاب می‌شود",
      scopeRefused: "خارج از حوزهٔ حقوقی",
      noAgents: "هیچ ایجنتی برای حساب شما فعال نیست.",
      needRequest: "متن درخواست خالی است.",
      thinking: "در حال تحلیل…",
      stop: "توقف",
      stopped: "اجرا متوقف شد.",
      newChat: "گفت‌وگوی تازه",
      historyEmpty: "هنوز درخواستی ثبت نشده است.",
      usage: "مصرف ماه",
      tokens: "توکن",
      requests: "درخواست",
      unlimited: "بی‌سقف",
      status: {
        IDLE: "آماده",
        WAITING: "در انتظار شاخه‌ها",
        PENDING: "در انتظار",
        RUNNING: "در حال اجرا",
        COMPLETED: "کامل",
        PARTIAL: "ناقص",
        FAILED: "ناموفق",
        REFUSED: "رد شد",
        REPLY: "پاسخ",
        BLOCKED: "مسدود",
        UNAUTHORIZED: "بدون دسترسی",
        CANCELLED: "متوقف",
        SKIPPED: "رد شد",
      },
      route: "مسیریاب",
      sources: "منابع",
      limits: "محدودیت‌ها",
      notices: "یادداشت",
      adminTitle: "مدیریت سامانه",
      users: "کاربران",
      overview: "نمای کلی",
      audit: "ممیزی",
      createUser: "ساخت حساب",
      displayName: "نام نمایشی",
      username: "نام کاربری",
      role: "نقش",
      admin: "مدیر",
      member: "کاربر",
      agentAccess: "دسترسی ایجنتی",
      quotaTokens: "سقف توکن ماهانه (۰ = بی‌سقف)",
      quotaRequests: "سقف درخواست ماهانه (۰ = بی‌سقف)",
      initialPassword: "گذرواژهٔ نخستین (خالی = تولید خودکار)",
      actions: "اقدام‌ها",
      resetPassword: "بازنشانی گذرواژه",
      revoke: "پایان نشست‌ها",
      deactivate: "غیرفعال کردن",
      activate: "فعال کردن",
      enabled: "فعال",
      disabled: "غیرفعال",
      edit: "ویرایش",
      saveChanges: "ذخیرهٔ تغییرها",
      newPasswordShown: "گذرواژهٔ تازه — فقط یک بار نمایش داده می‌شود",
      resetTitle: "بازنشانی گذرواژه",
      resetNote:
        "گذرواژهٔ تازه ساخته می‌شود و کاربر در ورود بعدی باید آن را تغییر دهد.",
      generate: "ساخت گذرواژه",
      copied: "کپی شد",
      copy: "کپی",
      overQuota: "بالاتر از سقف",
      adjustQuota: "تنظیم سقف",
      live: "جریان زندهٔ اجرا",
      liveEmpty: "پس از ارسال درخواست، همکاری ایجنت‌ها اینجا دیده می‌شود.",
      elapsed: "زمان",
      tokensUsed: "مصرف",
      signOut: "خروج",
      welcomeBack: "خوش آمدید",
      routing: "در حال انتخاب ایجنت…",
      finished: "پایان",
      cancelled: "متوقف شد",
      showExecution: "نمایش جزئیات",
      modelOff: "مدل زبانی پیکربندی نشده است؛ پاسخ‌ها ممکن نیست.",
      lessonsApplied: "درس اعمال‌شده",
      deepMode: "عمیق",
      correctAnswer: "اصلاح پاسخ",
      teachAgent: "این ایجنت را اصلاح کنید",
      memory: "حافظه",
      thoughts: "اندیشه",
      report: "گزارش",
      model: "مدل",
      routerNode: "مسیریاب",
      agentNode: "ایجنت",
      subAgentNode: "زیرایجنت",
      conflictsFound: "تعارض شاخه‌ها",
      exportWord: "خروجی Word",
      exportPdf: "خروجی PDF",
      pdfNeedsConverter: "ساخت PDF به LibreOffice روی سرور نیاز دارد.",
      gateApproved: "دروازه تأیید شد؛ اجرا ادامه یافت.",
      gateRejected: "دروازه رد شد.",
      synthesisNode: "جمع‌بندی",
      tierFree: "رایگان",
      tierStandard: "استاندارد",
      tierPremium: "ویژه",
      learnedRules: "قواعد آموخته‌شده",
      delete: "حذف",
      memoryEmpty: "هنوز درسی ثبت نشده است.",
      memoryHint: "زیر هر پاسخ دکمهٔ «اصلاح پاسخ» را بزنید و بگویید کار باید چطور انجام شود؛ ایجنت در اجرای بعدی همان قاعده را رعایت می‌کند.",
      houseRule: "قاعدهٔ سازمانی",
      myRule: "قاعدهٔ من",
      usesLabel: "بار اعمال",
      addRule: "افزودن قاعده",
      ruleText: "متن قاعده (مثلاً: همیشه مدت اخطار را با شمارهٔ بند نقل کن)",
      promote: "سازمانی کن",
      demote: "خصوصی کن",
      teaching: "در حال ثبت…",
      taught: "ثبت شد؛ در اجرای بعدی اعمال می‌شود.",
      teachTitle: "آموزش به ایجنت",
      teachNote: "به ایجنت بگویید چه چیزی را باید متفاوت انجام دهد.",
      correctionPlaceholder: "مثلاً: همیشه پیش از نتیجه‌گیری، بند فسخ و مدت اخطار را نقل کن…",
      correctedAnswer: "پاسخ درست (اختیاری)",
      correctedPlaceholder: "اگر پاسخ درست را می‌دانید، اینجا بنویسید تا به‌عنوان الگو ذخیره شود.",
      noThoughts: "برای این گره هنوز اندیشه‌ای ثبت نشده است.",
      memoryForNode: "قواعدی که این گره در اجراهای بعدی رعایت می‌کند",
      privacy: "حریم داده",
      privacyTab: "حریم داده",
      privacyHint: "پیش از هر فراخوانی مدل، متن بازبینی و ناشناس می‌شود؛ پاسخ مدل داخل همین سرور به نام‌های واقعی برگردانده می‌شود. تمرکز داده فقط از دادهٔ ناشناس ساخته می‌شود.",
      privacyOff: "گیت حریم داده خاموش است؛ متن خام به مدل می‌رود.",
      privacyBlocked: "ارسال متوقف شد: نشانهٔ کلید یا گذرواژه پیدا شد.",
      privacyTotals: "جمع بازبینی اجرا",
      privacyRemoved: "مقدار ناشناس‌شده",
      privacyCalls: "فراخوانی بازبینی‌شده",
      privacyMode: "حالت",
      privacyLevels: "سطح هر لایه",
      privacySubScope: "دامنهٔ درس",
      privacyWholeAgent: "کل ایجنت",
      privacyShot: "قواعد این ایجنت رعایت شود",
      citationsRemoved: "استناد بی‌منبع حذف شد",
      proposedRule: "پیشنهاد خودکار",
      proposedCount: "در انتظار تأیید",
      approveRule: "تأیید",
      ruleApproved: "قاعده تأیید شد و از اجرای بعدی اعمال می‌شود.",
      whyThisSource: "چرا این منبع",
      freeLadder: "نردبان رایگان",
      provider: "ارائه‌دهنده",
      freeBudget: "سهمیهٔ امروز",
      freePolicy: "سیاست",
      freeNone: "هیچ ارائه‌دهندهٔ رایگانی تنظیم نشده است (کلید را در محیط بگذارید).",
      freeSource: "فهرست از پروژهٔ Free-LLM",
      templatesTitle: "کتابخانهٔ قالب‌ها",
      templatesNote: "هر قالب نسخه‌دار است و مقایسهٔ نسخه‌ها بند‌به‌بند انجام می‌شود.",
      newTemplate: "قالب تازه",
      templateName: "نام قالب",
      templateText: "متن قالب",
      versionNote: "یادداشت این نسخه",
      saveTemplate: "ذخیره",
      saveAnyway: "ذخیره با وجود بند بی‌شماره",
      templateVersions: "نسخه‌ها",
      templateApplied: "بار استفاده",
      templateUnnumbered: "بند بی‌شماره",
      templateMissing: "بخش غایب",
      compareWithPrevious: "مقایسه با نسخهٔ قبل",
      newVersion: "نسخهٔ تازه",
      useTemplate: "استفاده در درخواست",
      deleteTemplate: "حذف",
      inUse: "این قالب به درخواست بعدی پیوست می‌شود.",
      diffAdded: "افزوده",
      diffRemoved: "حذف‌شده",
      diffChanged: "تغییر‌یافته",
      diffNone: "دو نسخه تفاوتی ندارند.",
      noTemplates: "هنوز قالبی ذخیره نشده است.",
      templateSaved: "قالب ذخیره شد.",
      versionSaved: "نسخهٔ تازه ذخیره شد.",
      templateDeleted: "قالب حذف شد.",
      similarity: "شباهت",
      documentTitle: "بازبینی سند پیوست",
      clausesFound: "بند شماره‌دار",
      unnumberedClauses: "بند بی‌شماره (پیش از امضا شماره‌گذاری شود)",
      missingClauses: "بندهای استاندارد یافت‌نشده:",
      factKind: "نوع",
      factValue: "مقدار",
      factClause: "بند",
      factDate: "تاریخ",
      factAmount: "مبلغ",
      factDuration: "مدت",
      factPercent: "درصد",
      chronology: "گاه‌نگاری",
      screeningTitle: "غربالگری محلی فهرست ممنوعیت",
      screeningRed: "تطابق قرمز",
      screeningYellow: "تطابق زرد",
      retrievalBest: "بهترین تطابق",
      retrievalWeak: "تطابق ضعیف",
      confidence: "درجهٔ اطمینان",
      steps: "گام‌ها",
      requestedBy: "سپارنده",
      openTree: "درخت اجرا",
      memories: "حافظهٔ ایجنت",
      confirmDelete: "این قاعده حذف شود؟",
      memoryNote: "قاعده‌های سازمانی برای همهٔ کاربرانِ آن ایجنت اعمال می‌شوند.",
      textRequired: "متن قاعده را بنویسید.",
      paused: "غیرفعال",
    },
    en: {
      signIn: "Sign in",
      signingIn: "Signing in…",
      changePassword: "Change password",
      newPassword: "New password",
      confirmPassword: "Repeat new password",
      currentPassword: "Current password",
      forcedTitle: "Password change required",
      forcedNote:
        "This is your first sign-in (or a password reset). Choose a new password before using the desk.",
      passwordRules: "At least 12 characters, mixing letters with digits or symbols.",
      save: "Save",
      cancel: "Cancel",
      close: "Close",
      send: "Send",
      placeholder: "State the legal question; you can paste the contract or document text…",
      you: "You",
      desk: "Desk",
      agents: "Agents",
      autoRoute: "Automatic routing",
      autoRouteHint: "The router selects the right agent",
      scopeRefused: "Outside legal scope",
      noAgents: "No agent is enabled for your account.",
      needRequest: "The request is empty.",
      thinking: "Analysing…",
      stop: "Stop",
      stopped: "Execution stopped.",
      newChat: "New conversation",
      historyEmpty: "No requests recorded yet.",
      usage: "Monthly usage",
      tokens: "tokens",
      requests: "requests",
      unlimited: "Unlimited",
      status: {
        IDLE: "Ready",
        WAITING: "Waiting for branches",
        PENDING: "Queued",
        RUNNING: "Running",
        COMPLETED: "Completed",
        PARTIAL: "Partial",
        FAILED: "Failed",
        REFUSED: "Declined",
        REPLY: "Reply",
        BLOCKED: "Blocked",
        UNAUTHORIZED: "Unauthorized",
        CANCELLED: "Cancelled",
        SKIPPED: "Skipped",
      },
      route: "Router",
      sources: "Sources",
      limits: "Limits",
      notices: "Notes",
      adminTitle: "Administration",
      users: "Users",
      overview: "Overview",
      audit: "Audit",
      createUser: "Create account",
      displayName: "Display name",
      username: "Username",
      role: "Role",
      admin: "Administrator",
      member: "Member",
      agentAccess: "Agent access",
      quotaTokens: "Monthly token ceiling (0 = unlimited)",
      quotaRequests: "Monthly request ceiling (0 = unlimited)",
      initialPassword: "Initial password (empty = generated)",
      actions: "Actions",
      resetPassword: "Reset password",
      revoke: "End sessions",
      deactivate: "Disable",
      activate: "Enable",
      enabled: "Enabled",
      disabled: "Disabled",
      edit: "Edit",
      saveChanges: "Save changes",
      newPasswordShown: "New password — shown once",
      resetTitle: "Reset password",
      resetNote: "A new password is generated; the user must change it at next sign-in.",
      generate: "Generate",
      copied: "Copied",
      copy: "Copy",
      overQuota: "Over quota",
      adjustQuota: "Adjust ceiling",
      live: "Live orchestration",
      liveEmpty: "Send a request: the agents' collaboration appears here.",
      elapsed: "Time",
      tokensUsed: "Used",
      signOut: "Sign out",
      welcomeBack: "Welcome back",
      routing: "Selecting an agent…",
      finished: "Done",
      cancelled: "Stopped",
      showExecution: "Show details",
      modelOff: "No language model is configured; answers are unavailable.",
      lessonsApplied: "lessons applied",
      deepMode: "Deep",
      correctAnswer: "Correct this answer",
      teachAgent: "Correct this agent",
      memory: "Memory",
      thoughts: "Reasoning",
      report: "Report",
      model: "Model",
      routerNode: "Router",
      agentNode: "Agent",
      subAgentNode: "Sub-agent",
      conflictsFound: "cross-branch conflict(s)",
      exportWord: "Word",
      exportPdf: "PDF",
      pdfNeedsConverter: "PDF export needs LibreOffice on the server.",
      gateApproved: "Gate approved; the run continues.",
      gateRejected: "Gate rejected.",
      synthesisNode: "Synthesis",
      tierFree: "Free",
      tierStandard: "Standard",
      tierPremium: "Premium",
      learnedRules: "Learned rules",
      delete: "Delete",
      memoryEmpty: "Nothing has been learned yet.",
      memoryHint: "Under any answer press “Correct this answer” and say how the work should be done; the agent follows that rule on the next run.",
      houseRule: "House rule",
      myRule: "My rule",
      usesLabel: "applied",
      addRule: "Add a rule",
      ruleText: "Rule text (e.g. always quote the notice period with its clause number)",
      promote: "Make it a house rule",
      demote: "Make it private",
      teaching: "Saving…",
      taught: "Saved; it will be applied on the next run.",
      teachTitle: "Teach the agent",
      teachNote: "Tell the agent what it should do differently.",
      correctionPlaceholder: "e.g. always quote the termination clause and the notice period before concluding…",
      correctedAnswer: "Correct answer (optional)",
      correctedPlaceholder: "If you know the right answer, write it here to be stored as a model.",
      noThoughts: "This node has not recorded a thought yet.",
      memoryForNode: "Rules this node will follow on later runs",
      privacy: "Data privacy",
      privacyTab: "Privacy",
      privacyHint: "Before every model call the text is audited and anonymised; the model's answer is re-identified inside this server. Only the anonymised text ever leaves the process.",
      privacyOff: "The privacy gate is off: raw text goes to the model.",
      privacyBlocked: "The call was stopped: a key or password was detected.",
      privacyTotals: "Execution privacy total",
      privacyRemoved: "values anonymised",
      privacyCalls: "gated calls",
      privacyMode: "mode",
      privacyLevels: "levels",
      privacySubScope: "Lesson scope",
      privacyWholeAgent: "whole agent",
      privacyShot: "teach this agent",
      citationsRemoved: "unsourced citations removed",
      proposedRule: "auto-drafted",
      proposedCount: "awaiting approval",
      approveRule: "Approve",
      ruleApproved: "Approved; the rule applies from the next run.",
      whyThisSource: "Why this source",
      freeLadder: "Free ladder",
      provider: "Provider",
      freeBudget: "Today's allowance",
      freePolicy: "Policy",
      freeNone: "No free provider is configured (set a key in the environment).",
      freeSource: "Catalogue from the Free-LLM project",
      templatesTitle: "Template library",
      templatesNote: "Every template is versioned; comparisons run clause by clause.",
      newTemplate: "New template",
      templateName: "Template name",
      templateText: "Template text",
      versionNote: "Note for this version",
      saveTemplate: "Save",
      saveAnyway: "Save despite unnumbered clauses",
      templateVersions: "Versions",
      templateApplied: "Times used",
      templateUnnumbered: "Unnumbered",
      templateMissing: "Missing sections",
      compareWithPrevious: "Compare with previous",
      newVersion: "New version",
      useTemplate: "Use in a request",
      deleteTemplate: "Delete",
      inUse: "This template will be attached to the next request.",
      diffAdded: "Added",
      diffRemoved: "Removed",
      diffChanged: "Changed",
      diffNone: "The two versions are identical.",
      noTemplates: "No template saved yet.",
      templateSaved: "Template saved.",
      versionSaved: "New version saved.",
      templateDeleted: "Template deleted.",
      similarity: "similarity",
      documentTitle: "Attachment audit",
      clausesFound: "numbered clauses",
      unnumberedClauses: "unnumbered clause(s) — number them before signature",
      missingClauses: "standard clauses not found:",
      factKind: "kind",
      factValue: "value",
      factClause: "clause",
      factDate: "date",
      factAmount: "amount",
      factDuration: "duration",
      factPercent: "percent",
      chronology: "Chronology",
      screeningTitle: "Local watchlist screening",
      screeningRed: "red hit",
      screeningYellow: "yellow hit",
      retrievalBest: "best match",
      retrievalWeak: "weak match",
      confidence: "confidence",
      steps: "Steps",
      requestedBy: "Requested by",
      openTree: "Orchestration tree",
      memories: "Agent memory",
      confirmDelete: "Delete this rule?",
      memoryNote: "House rules apply to every user of that agent.",
      textRequired: "Write the rule text.",
      paused: "Paused",
    },
  };
  const s = (key) => {
    const dict = STR[state.lang] || STR.fa;
    const value = dict[key];
    return value === undefined ? key : value;
  };
  const statusLabel = (status) => (s("status") && s("status")[status]) || status;

  function escapeHtml(value) {
    return String(value == null ? "" : value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  /** Minimal, safe markdown: escapes first, then applies a small subset. */
  function md(text) {
    if (!text) return "";
    const blocks = [];
    let src = String(text).replace(/\r\n/g, "\n");
    // fenced code
    src = src.replace(/```([a-zA-Z0-9_-]*)\n([\s\S]*?)```/g, (_, lang, code) => {
      blocks.push(`<pre><code>${escapeHtml(code.replace(/\n$/, ""))}</code></pre>`);
      return `\u0000${blocks.length - 1}\u0000`;
    });
    const inline = (line) => {
      let out = escapeHtml(line);
      out = out.replace(/`([^`]+)`/g, "<code>$1</code>");
      out = out.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
      out = out.replace(/(^|[\s(])\*([^*\n]+)\*/g, "$1<em>$2</em>");
      out = out.replace(/_([^_\n]+)_/g, "<em>$1</em>");
      out = out.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, (_m, label, url) => {
        return `<a href="${url}" target="_blank" rel="noopener noreferrer">${label}</a>`;
      });
      // citation markers
      out = out.replace(/\[(\d+)\]/g, '<span class="tag">[$1]</span>');
      return out;
    };
    const lines = src.split("\n");
    const html = [];
    let list = null;
    const closeList = () => {
      if (list) {
        html.push(list.ordered ? "</ol>" : "</ul>");
        list = null;
      }
    };
    for (const rawLine of lines) {
      const line = rawLine.trimEnd();
      const codeMatch = line.match(/^\u0000(\d+)\u0000$/);
      if (codeMatch) {
        closeList();
        html.push(blocks[Number(codeMatch[1])]);
        continue;
      }
      if (!line.trim()) {
        closeList();
        continue;
      }
      const heading = line.match(/^(#{1,4})\s+(.*)$/);
      if (heading) {
        closeList();
        const level = Math.min(3, Math.max(2, heading[1].length));
        html.push(`<h${level}>${inline(heading[2])}</h${level}>`);
        continue;
      }
      if (/^\s*([-*]|\d+\.)\s+/.test(line)) {
        const ordered = /^\s*\d+\.\s+/.test(line);
        if (!list || list.ordered !== ordered) {
          closeList();
          list = { ordered };
          html.push(ordered ? "<ol>" : "<ul>");
        }
        html.push(`<li>${inline(line.replace(/^\s*([-*]|\d+\.)\s+/, ""))}</li>`);
        continue;
      }
      if (/^>\s?/.test(line)) {
        closeList();
        html.push(`<blockquote>${inline(line.replace(/^>\s?/, ""))}</blockquote>`);
        continue;
      }
      if (/^(-{3,}|\*{3,})$/.test(line.trim())) {
        closeList();
        html.push("<hr />");
        continue;
      }
      closeList();
      html.push(`<p>${inline(line)}</p>`);
    }
    closeList();
    return html.join("");
  }

  function fmtNum(value) {
    const n = Number(value || 0);
    return n.toLocaleString(state.lang === "fa" ? "fa-IR" : "en-US");
  }

  function fmtTime(ms) {
    if (!ms) return "—";
    const date = new Date(Number(ms));
    if (Number.isNaN(date.getTime())) return "—";
    return date.toLocaleString(state.lang === "fa" ? "fa-IR" : "en-US", {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  function duration(record) {
    const start = Number(record.created_at || 0);
    const end = Number(record.updated_at || start);
    if (!start || !end || end < start) return "—";
    const seconds = Math.max(1, Math.round((end - start) / 1000));
    return state.lang === "fa" ? `${seconds} ثانیه` : `${seconds}s`;
  }

  // ---------------------------------------------------------------- API
  class ApiError extends Error {
    constructor(status, code, message, messageFa) {
      super(message || "request failed");
      this.status = status;
      this.code = code;
      this.messageFa = messageFa;
    }
    localized() {
      if (state.lang === "fa" && this.messageFa) return this.messageFa;
      return this.message;
    }
  }

  async function api(path, options = {}) {
    const { method = "GET", body } = options;
    const headers = { "X-LB-CSRF": "1" };
    if (body !== undefined) headers["Content-Type"] = "application/json";
    let response;
    try {
      response = await fetch(path, {
        method,
        headers,
        credentials: "same-origin",
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    } catch (err) {
      throw new ApiError(0, "network", t("network"), t("network"));
    }
    let data = null;
    const text = await response.text();
    if (text) {
      try {
        data = JSON.parse(text);
      } catch (_) {
        data = null;
      }
    }
    if (!response.ok) {
      const error = (data && data.error) || {};
      const failure = new ApiError(
        response.status,
        error.code || "error",
        error.message || t("generic"),
        error.message_fa || error.message || t("generic")
      );
      failure.data = data || {};
      throw failure;
    }
    return data || {};
  }

  // ---------------------------------------------------------------- toast
  let toastTimer = null;
  function toast(message, isError = false) {
    const node = $("#toast");
    node.textContent = message;
    node.classList.toggle("error", Boolean(isError));
    node.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      node.hidden = true;
    }, 4200);
  }

  // ---------------------------------------------------------------- modal
  function openModal({ title, body, footer }) {
    $("#modal-title").textContent = title;
    $("#modal-body").innerHTML = body;
    const foot = $("#modal-foot");
    foot.innerHTML = "";
    (footer || []).forEach((button) => {
      const el = document.createElement("button");
      el.className = `btn ${button.className || ""}`.trim();
      el.type = "button";
      el.textContent = button.label;
      el.addEventListener("click", () => button.onClick && button.onClick(el));
      foot.appendChild(el);
    });
    $("#modal-root").hidden = false;
  }

  function closeModal() {
    $("#modal-root").hidden = true;
    $("#modal-body").innerHTML = "";
    $("#modal-foot").innerHTML = "";
  }

  $("#modal-close").addEventListener("click", closeModal);
  $(".modal-backdrop").addEventListener("click", closeModal);

  async function copyToClipboard(value) {
    try {
      await navigator.clipboard.writeText(value);
      toast(s("copied"));
    } catch (_) {
      toast(t("generic"), true);
    }
  }

  // ---------------------------------------------------------------- language
  function applyLang() {
    document.documentElement.lang = state.lang;
    document.documentElement.dir = state.lang === "fa" ? "rtl" : "ltr";
    localStorage.setItem("lb.lang", state.lang);
    const toggle = $("#login-lang");
    if (toggle) toggle.textContent = state.lang === "fa" ? "EN" : "فا";
    const btnLang = $("#btn-lang");
    if (btnLang) btnLang.textContent = state.lang === "fa" ? "EN" : "فا";
    const input = $("#composer-input");
    if (input) input.placeholder = s("placeholder");
    // re-render dynamic surfaces
    if (state.me) {
      renderAgentList();
      renderScenarios();
      renderUsage();
      renderDeep();
      stageSig = "";
      if (state.lastRecord) renderRecord(state.lastRecord, { silent: true });
      else renderOrchestration(null);
      if (state.view === "memory") renderMemoryView();
      if (state.selectedNode) renderPanel();
    }
  }

  function toggleLang() {
    state.lang = state.lang === "fa" ? "en" : "fa";
    applyLang();
  }

  $("#login-lang").addEventListener("click", toggleLang);
  $("#btn-lang").addEventListener("click", toggleLang);

  // ---------------------------------------------------------------- views
  function showView(name) {
    state.view = name;
    $("#view-login").hidden = name !== "login";
    // The app shell stays mounted behind history/admin so live state survives.
    $("#view-app").hidden = name === "login";
    $("#view-history").hidden = name !== "history";
    $("#view-admin").hidden = name !== "admin";
    $("#view-memory").hidden = name !== "memory";
    $("#view-templates").hidden = name !== "templates";
  }

  function switchTab(view) {
    $$(".rail-tab").forEach((tab) => tab.classList.toggle("active", tab.dataset.view === view));
    if (view === "history") {
      showView("history");
      loadHistory();
    } else if (view === "admin") {
      showView("admin");
      loadAdmin(state.adminTab);
    } else if (view === "memory") {
      showView("memory");
      loadMemory();
    } else if (view === "templates") {
      showView("templates");
      loadTemplates();
    } else {
      showView("app");
    }
    // chat-hidden sections when in admin/history: hide workspace gracefully
    const isChat = view === "chat";
    $(".workspace").style.display = isChat ? "" : "none";
    $(".banner").style.display = isChat ? "" : "none";
  }

  $$(".rail-tab").forEach((tab) => {
    tab.addEventListener("click", () => switchTab(tab.dataset.view));
  });
  $$("[data-back]").forEach((btn) => {
    btn.addEventListener("click", () => switchTab(btn.dataset.back));
  });
  $$(".admin-tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      state.adminTab = tab.dataset.tab;
      $$(".admin-tab").forEach((el) => el.classList.toggle("active", el === tab));
      $$(".admin-panel").forEach((panel) => panel.classList.remove("active"));
      const panel = $(`#admin-${tab.dataset.tab}`);
      if (panel) panel.classList.add("active");
      loadAdmin(tab.dataset.tab);
    });
  });

  // ---------------------------------------------------------------- login
  $("#login-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const errorBox = $("#login-error");
    const submit = $("#login-submit");
    errorBox.hidden = true;
    submit.disabled = true;
    try {
      const data = await api("/api/auth/login", {
        method: "POST",
        body: {
          username: $("#login-username").value.trim(),
          password: $("#login-password").value,
        },
      });
      $("#login-password").value = "";
      await afterLogin(data);
    } catch (err) {
      errorBox.textContent = err.localized();
      errorBox.hidden = false;
    } finally {
      submit.disabled = false;
    }
  });

  async function afterLogin(data) {
    state.me = data.user;
    state.bootstrapPasswordInUse = Boolean(data.bootstrap_password_in_use);
    if (data.must_change_password) {
      $("#view-login").hidden = true;
      promptPasswordChange(true);
      return;
    }
    await enterApp();
  }

  async function enterApp() {
    const me = await api("/api/me");
    state.me = me.user;
    state.bootstrapPasswordInUse = Boolean(me.bootstrap_password_in_use);
    state.agents = me.agents || [];
    const adminTabBtn = $('.rail-tab[data-view="admin"]');
    if (adminTabBtn) adminTabBtn.hidden = !(state.me && state.me.is_admin);
    $("#view-login").hidden = true;
    renderMe();
    renderAgentList();
    renderScenarios();
    renderUsage();
    stageSig = "";
    renderOrchestration(state.lastRecord || null);
    showView("app");
    switchTab("chat");
    if (me.must_change_password) promptPasswordChange(true);
    if (!state.historyLoaded) {
      loadHistory(true);
    }
    if (me.system && me.system.model_configured === false) {
      toast(s("modelOff"), true);
    }
    const banner = $("#banner-bootstrap");
    if (banner) banner.hidden = !state.bootstrapPasswordInUse;
  }

  function renderMe() {
    if (!state.me) return;
    const initials = (state.me.display_name || state.me.username || "?")
      .trim()
      .slice(0, 1)
      .toUpperCase();
    $("#user-avatar").textContent = initials;
    $("#user-name").textContent = state.me.display_name || state.me.username;
    $("#user-role").textContent = state.me.is_admin ? s("admin") : s("member");
    $("#topbar-sub").textContent = state.me.username;
  }

  $("#btn-logout").addEventListener("click", async () => {
    try {
      await api("/api/auth/logout", { method: "POST" });
    } catch (_) {
      /* ignore */
    }
    closeStream();
    state.me = null;
    state.lastRecord = null;
    $("#messages").innerHTML = "";
    $("#live-feed").innerHTML = "";
    $("#stage-nodes").innerHTML = "";
    $("#stage-edges").innerHTML = "";
    $("#stage-nodes").style.height = "0px";
    stageSig = "";
    state.memory = [];
    closeNode();
    $("#view-app").hidden = true;
    $("#view-login").hidden = false;
  });

  $("#banner-password").addEventListener("click", () => promptPasswordChange(false));

  function promptPasswordChange(forced) {
    const body = `
      <p class="muted-block">${escapeHtml(s("forcedNote"))}</p>
      <p class="muted-block" style="font-size:12px">${escapeHtml(s("passwordRules"))}</p>
      <div id="pw-error" class="form-error" hidden></div>
      <label class="field"><span>${escapeHtml(s("currentPassword"))}</span>
        <input id="pw-current" type="password" autocomplete="current-password" /></label>
      <label class="field"><span>${escapeHtml(s("newPassword"))}</span>
        <input id="pw-new" type="password" autocomplete="new-password" /></label>
      <label class="field"><span>${escapeHtml(s("confirmPassword"))}</span>
        <input id="pw-confirm" type="password" autocomplete="new-password" /></label>`;
    const footer = [];
    if (!forced) {
      footer.push({ label: s("cancel"), className: "btn-ghost", onClick: closeModal });
    }
    footer.push({
      label: s("save"),
      className: "btn-primary",
      onClick: async (btn) => {
        const current = $("#pw-current").value;
        const next = $("#pw-new").value;
        const confirm = $("#pw-confirm").value;
        const errorBox = $("#pw-error");
        errorBox.hidden = true;
        if (next !== confirm) {
          errorBox.textContent = state.lang === "fa" ? "تکرار گذرواژه یکسان نیست." : "The passwords do not match.";
          errorBox.hidden = false;
          return;
        }
        btn.disabled = true;
        try {
          await api("/api/auth/change-password", {
            method: "POST",
            body: { current_password: current, new_password: next },
          });
          closeModal();
          toast(state.lang === "fa" ? "گذرواژه تغییر کرد." : "Password changed.");
          await enterApp();
        } catch (err) {
          errorBox.textContent = err.localized();
          errorBox.hidden = false;
        } finally {
          btn.disabled = false;
        }
      },
    });
    openModal({ title: s("forcedTitle"), body, footer });
  }

  // ---------------------------------------------------------------- agents
  const ICONS = {
    scale: "i-scale",
    scroll: "i-scroll",
    magnifier: "i-magnifier",
    shield: "i-shield",
    stamp: "i-stamp",
    gavel: "i-gavel",
    globe: "i-globe",
    spark: "i-spark",
    compass: "i-compass",
    book: "i-book",
    map: "i-map",
    gauge: "i-gauge",
    pen: "i-pen",
    folder: "i-folder",
    facts: "i-facts",
    split: "i-split",
    scan: "i-scan",
    users: "i-users",
    layers: "i-layers",
    library: "i-library",
    quill: "i-quill",
    clock: "i-clock",
    evidence: "i-evidence",
    debate: "i-debate",
    gate: "i-gate",
    extract: "i-extract",
    star: "i-star",
    memory: "i-memory",
    route: "i-route",
    brain: "i-brain",
    bolt: "i-bolt",
    coin: "i-coin",
    teach: "i-teach",
  };
  const iconId = (key) => ICONS[key] || "i-spark";
  const agentById = (id) => state.agents.find((agent) => agent.id === id) || null;
  const agentLabel = (agent) =>
    agent ? (state.lang === "fa" ? agent.label_fa : agent.label_en) : "";
  const agentTagline = (agent) =>
    agent ? (state.lang === "fa" ? agent.tagline_fa : agent.tagline_en) : "";

  /// The four demonstration scenarios, as buttons above the composer. Picking
  /// one selects the branches it needs and puts its brief in the box, then runs
  /// it — the point is to see the structure work, not to type a prompt.
  function renderScenarios() {
    const strip = $("#scenarios");
    if (!strip) return;
    strip.innerHTML = SCENARIOS.map((scenario, index) => {
      const label = state.lang === "fa" ? scenario.label_fa : scenario.label_en;
      return `<button type="button" class="scenario" data-scenario="${scenario.id}" style="--i:${index}">
        <svg><use href="#${iconId(scenario.icon)}"/></svg>
        <span>${escapeHtml(label)}</span>
      </button>`;
    }).join("");
    $$(".scenario", strip).forEach((button) => {
      button.addEventListener("click", () => {
        if (state.busy) {
          toast(state.lang === "fa" ? "یک اجرا در جریان است؛ کمی صبر کنید." : "a run is in flight; one moment.", true);
          return;
        }
        const scenario = SCENARIOS.find((item) => item.id === button.dataset.scenario);
        if (!scenario) return;
        const available = new Set(state.agents.map((agent) => agent.id));
        state.selection = scenario.agents.filter((id) => available.has(id));
        renderAgentList();
        input.value = state.lang === "fa" ? scenario.text_fa : scenario.text_en;
        autoGrow();
        input.focus();
        if ($("#composer")) {
          $("#composer").dispatchEvent(new window.Event("submit", { cancelable: true, bubbles: true }));
        }
      });
    });
  }

  function renderAgentList() {
    const list = $("#agent-list");
    if (!list) return;
    list.innerHTML = "";
    const auto = document.createElement("button");
    auto.type = "button";
    auto.className = `agent-card${state.selection.length === 0 ? " selected" : ""}`;
    auto.style.setProperty("--agent-accent", "#7dd3fc");
    auto.innerHTML = `
      <div class="agent-avatar"><svg><use href="#i-spark"/></svg></div>
      <div class="agent-meta"><strong>${escapeHtml(s("autoRoute"))}</strong><span>${escapeHtml(s("autoRouteHint"))}</span></div>
      <span class="agent-check"><svg><use href="#i-check"/></svg></span>`;
    auto.addEventListener("click", () => {
      state.selection = [];
      renderAgentList();
    });
    list.appendChild(auto);

    if (!state.agents.length) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = s("noAgents");
      list.appendChild(empty);
      return;
    }
    state.agents.forEach((agent) => {
      const card = document.createElement("button");
      card.type = "button";
      const selected = state.selection.includes(agent.id);
      card.className = `agent-card${selected ? " selected" : ""}${agent.available === false ? " unavailable" : ""}`;
      card.dataset.agent = agent.id;
      card.style.setProperty("--agent-accent", agent.accent || "#7dd3fc");
      card.innerHTML = `
        <div class="agent-avatar"><svg><use href="#${iconId(agent.icon)}"/></svg></div>
        <div class="agent-meta">
          <strong>${escapeHtml(agentLabel(agent))}</strong>
          <span>${escapeHtml(agentTagline(agent))}</span>
        </div>
        <span class="agent-check"><svg><use href="#i-check"/></svg></span>`;
      card.addEventListener("click", () => {
        if (agent.available === false) {
          toast(state.lang === "fa" ? agent.unavailable_reason_fa : agent.unavailable_reason, true);
          return;
        }
        const index = state.selection.indexOf(agent.id);
        if (index >= 0) state.selection.splice(index, 1);
        else state.selection.push(agent.id);
        renderAgentList();
      });
      list.appendChild(card);
    });
  }

  function markAgentRunning(agentId, status) {
    const card = $(`.agent-card[data-agent="${agentId}"]`);
    if (!card) return;
    card.classList.toggle("running", status === "RUNNING" || status === "PENDING");
    card.classList.toggle("done", status === "COMPLETED");
  }

  // ---------------------------------------------------------------- usage
  async function renderUsage() {
    if (!state.me) return;
    let usage = state.me.usage;
    try {
      usage = await api("/api/usage");
    } catch (_) {
      /* fall back to the value from /api/me */
    }
    if (!usage) return;
    const quota = Number(usage.quota && usage.quota.monthly_tokens) || 0;
    const used = Number(usage.total_tokens || 0);
    const fill = $("#usage-fill");
    const text = $("#usage-text");
    if (!fill || !text) return;
    if (quota > 0) {
      const percent = Math.min(100, Math.round((used / quota) * 100));
      fill.style.width = `${percent}%`;
      text.textContent = `${fmtNum(used)} / ${fmtNum(quota)} ${s("tokens")}`;
    } else {
      fill.style.width = used > 0 ? "12%" : "0%";
      text.textContent = `${fmtNum(used)} ${s("tokens")} · ${s("unlimited")}`;
    }
  }

  // ---------------------------------------------------------------- composer
  const input = $("#composer-input");
  const autoGrow = () => {
    input.style.height = "auto";
    input.style.height = `${Math.min(190, input.scrollHeight)}px`;
  };
  input.addEventListener("input", autoGrow);
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      $("#composer").requestSubmit();
    }
  });

  const deepBtn = $("#btn-deep");
  function renderDeep() {
    if (!deepBtn) return;
    deepBtn.classList.toggle("on", state.deep);
    deepBtn.setAttribute("aria-pressed", state.deep ? "true" : "false");
  }
  if (deepBtn) {
    deepBtn.addEventListener("click", () => {
      state.deep = !state.deep;
      localStorage.setItem("lb.deep", state.deep ? "1" : "0");
      renderDeep();
      toast(
        state.deep
          ? state.lang === "fa"
            ? "حالت عمیق روشن شد: همهٔ ایجنت‌ها با قوی‌ترین مدل کار می‌کنند."
            : "Deep mode on: every specialist uses the strongest model."
          : state.lang === "fa"
          ? "حالت عمیق خاموش شد: کارهای سبک روی مدل‌های رایگان می‌مانند."
          : "Deep mode off: light work stays on the free tiers."
      );
    });
  }
  renderDeep();

  $("#btn-attach").addEventListener("click", () => $("#file-input").click());
  $("#file-input").addEventListener("change", async (event) => {
    const files = Array.from(event.target.files || []);
    for (const file of files.slice(0, 5)) {
      if (file.size > 2 * 1024 * 1024) {
        toast(state.lang === "fa" ? "حجم فایل بیش از ۲ مگابایت است." : "File is larger than 2 MB.", true);
        continue;
      }
      const text = await file.text();
      if (state.attachments.length >= 5) break;
      state.attachments.push({ name: file.name, text });
    }
    event.target.value = "";
    renderAttachments();
  });

  // Pasting a long block adds it as an attachment, keeping the question short.
  input.addEventListener("paste", (event) => {
    const text = event.clipboardData && event.clipboardData.getData("text");
    if (text && text.length > 1800 && state.attachments.length < 5) {
      event.preventDefault();
      state.attachments.push({
        name: state.lang === "fa" ? `سند-${state.attachments.length + 1}.txt` : `document-${state.attachments.length + 1}.txt`,
        text,
      });
      renderAttachments();
      toast(state.lang === "fa" ? "متن بلند به‌عنوان پیوست اضافه شد." : "Long text added as an attachment.");
    }
  });

  function renderAttachments() {
    const strip = $("#attachment-strip");
    strip.innerHTML = "";
    state.attachments.forEach((attachment, index) => {
      const chip = document.createElement("span");
      chip.className = "attachment-chip";
      chip.innerHTML = `<span>${escapeHtml(attachment.name)} · ${fmtNum(attachment.text.length)}</span>
        <button type="button" aria-label="remove"><svg><use href="#i-x"/></svg></button>`;
      chip.querySelector("button").addEventListener("click", () => {
        state.attachments.splice(index, 1);
        renderAttachments();
      });
      strip.appendChild(chip);
    });
  }

  $("#composer").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (state.busy) return;
    const text = input.value.trim();
    if (!text && !state.attachments.length) {
      toast(s("needRequest"), true);
      return;
    }
    await dispatch(text);
  });

  // ---------------------------------------------------------------- messages
  function addMessage({ role, html, meta, extraClass }) {
    const container = $("#messages");
    const wrapper = document.createElement("div");
    wrapper.className = `msg ${role}`;
    const initial = role === "user"
      ? (state.me && state.me.display_name ? state.me.display_name.slice(0, 1) : "?")
      : "";
    wrapper.innerHTML = `
      <div class="msg-avatar">${role === "user" ? escapeHtml(initial) : '<svg><use href="#i-scale"/></svg>'}</div>
      <div class="msg-body">
        <div class="msg-bubble ${extraClass || ""}">${html}</div>
        ${meta ? `<div class="msg-meta">${meta}</div>` : ""}
      </div>`;
    container.appendChild(wrapper);
    container.scrollTop = container.scrollHeight;
    return wrapper;
  }

  function tagsFor(record) {
    const parts = [];
    if (record.status) {
      const cls = ["COMPLETED"].includes(record.status)
        ? "ok"
        : ["REFUSED", "CANCELLED", "PARTIAL"].includes(record.status)
        ? "warn"
        : ["FAILED", "UNAUTHORIZED"].includes(record.status)
        ? "bad"
        : "";
      parts.push(`<span class="tag ${cls}">${escapeHtml(statusLabel(record.status))}</span>`);
    }
    const router = record.router || {};
    const agents = Array.isArray(router.agents) ? router.agents : [];
    if (agents.length) {
      const names = agents
        .map((id) => agentLabel(agentById(id)) || id)
        .join(" + ");
      parts.push(`<span class="tag">${escapeHtml(names)}</span>`);
    }
    if (record.usage && Number(record.usage.total_tokens) > 0) {
      parts.push(`<span class="tag">${fmtNum(record.usage.total_tokens)} ${escapeHtml(s("tokens"))}</span>`);
    }
    const cost = Number((record.usage || {}).cost_usd || 0);
    if (cost > 0) parts.push(`<span class="tag">$${cost.toFixed(4)}</span>`);
    const lessons = Array.isArray(record.memory_applied) ? record.memory_applied : [];
    if (lessons.length) {
      parts.push(
        `<span class="tag memory-tag" title="${escapeHtml(
          lessons.map((item) => (state.lang === "fa" ? item.label_fa : item.label_en) + ": " + item.text).join("\n")
        )}"><svg class="tag-icon"><use href="#i-memory"/></svg>${fmtNum(lessons.length)} ${escapeHtml(s("lessonsApplied"))}</span>`
      );
    }
    const screening = record.screening || {};
    if (screening.verdict && screening.verdict !== "green" && Number(screening.entries) > 0) {
      const hits = Array.isArray(screening.hits) ? screening.hits : [];
      const detail = hits
        .map((hit) => `${hit.name} — ${hit.verdict} (${Math.round(Number(hit.score) * 100)}٪)`)
        .join("\n");
      parts.push(
        `<span class="tag screening-tag ${screening.verdict}" title="${escapeHtml(detail)}"><svg class="tag-icon"><use href="#i-scan"/></svg>${escapeHtml(
          s(screening.verdict === "red" ? "screeningRed" : "screeningYellow")
        )}</span>`
      );
    }

    const conflicts = Array.isArray(record.conflicts) ? record.conflicts : [];
    if (conflicts.length) {
      const detail = conflicts
        .map(
          (ticket) =>
            `${ticket.issue} — ${ticket.resolution || "open"}${ticket.cycle ? ` (${ticket.cycle})` : ""}`
        )
        .join("\n");
      parts.push(
        `<span class="tag conflict-tag" title="${escapeHtml(detail)}"><svg class="tag-icon"><use href="#i-debate"/></svg>${fmtNum(
          conflicts.length
        )} ${escapeHtml(s("conflictsFound"))}</span>`
      );
    }

    const privacyTotals = (record.privacy || {}).totals || {};
    if (Number(privacyTotals.total) > 0) {
      const detail = (privacyTotals.categories || [])
        .filter((item) => Number(item.count) > 0)
        .map((item) => `${privacyLabel(item.category)}: ${fmtNum(item.count)}`)
        .join("\n");
      parts.push(
        `<span class="tag privacy-tag" title="${escapeHtml(detail)}"><svg class="tag-icon"><use href="#i-shield"/></svg>${fmtNum(
          Number(privacyTotals.total)
        )} ${escapeHtml(s("privacyRemoved"))}</span>`
      );
    }
    if (record.deep) {
      parts.push(`<span class="tag deep-tag"><svg class="tag-icon"><use href="#i-bolt"/></svg>${escapeHtml(s("deepMode"))}</span>`);
    }
    parts.push(`<span class="tag">${escapeHtml(duration(record))}</span>`);
    return parts.join("");
  }

  // ---------------------------------------------------------------- dispatch
  async function dispatch(text) {
    const attachments = state.attachments.slice();
    const selection = state.selection.slice();
    input.value = "";
    autoGrow();
    state.attachments = [];
    renderAttachments();
    state.templateId = null;
    renderTemplateStrip();

    addMessage({ role: "user", html: `<div class="md">${md(text || (state.lang === "fa" ? "(سند پیوست)" : "(attached document)"))}</div>` });
    const placeholder = addMessage({
      role: "assistant",
      html: `<div class="md"><p class="muted-block">${escapeHtml(s("thinking"))} <span class="typing"><i></i><i></i><i></i></span></p></div>`,
    });

    state.busy = true;
    $("#btn-send").disabled = true;
    try {
      const body = { request: text || "تحلیل سند پیوست", language: state.lang };
      if (state.deep) body.deep = true;
      if (selection.length) body.agents = selection;
      if (attachments.length) body.attachments = attachments;
      if (state.templateId) body.template_id = state.templateId;
      const result = await api("/api/dispatch", { method: "POST", body });
      state.currentExecution = result.execution_id;
      openStream(result.execution_id, placeholder);
    } catch (err) {
      const bubble = placeholder.querySelector(".msg-bubble");
      bubble.classList.add("failed");
      bubble.innerHTML = `<div class="md"><p>${escapeHtml(err.localized())}</p></div>`;
      state.busy = false;
      $("#btn-send").disabled = false;
    }
  }

  function openStream(executionId, placeholder) {
    closeStream();
    $("#btn-cancel").hidden = false;
    const stream = new EventSource(`/api/executions/${executionId}/stream`);
    state.stream = stream;
    let lastRecord = null;

    const handle = (record, done) => {
      state.lastRecord = record;
      renderRecord(record, { placeholder, live: !done });
      if (done) {
        finishExecution(record);
      }
    };

    stream.addEventListener("snapshot", (event) => {
      try {
        handle(JSON.parse(event.data), false);
      } catch (_) {
        /* ignore malformed frame */
      }
    });
    stream.addEventListener("done", (event) => {
      try {
        handle(JSON.parse(event.data), true);
      } catch (_) {
        /* ignore */
      }
    });
    stream.onerror = () => {
      // The server closes the stream after `done`; only surface a real failure.
      if (state.busy) {
        setTimeout(async () => {
          if (!state.busy) return;
          try {
            const record = await api(`/api/executions/${executionId}`);
            lastRecord = record;
            handle(record, true);
          } catch (_) {
            /* leave the placeholder in place */
          }
        }, 1200);
      }
    };
  }

  function finishExecution(record) {
    closeStream();
    state.busy = false;
    $("#btn-send").disabled = false;
    $("#btn-cancel").hidden = true;
    renderUsage();
    if (state.historyLoaded) loadHistory(true);
  }

  function closeStream() {
    if (state.stream) {
      state.stream.close();
      state.stream = null;
    }
  }

  $("#btn-cancel").addEventListener("click", async () => {
    if (!state.currentExecution) return;
    try {
      await api(`/api/executions/${state.currentExecution}/cancel`, { method: "POST" });
      toast(s("stopped"));
    } catch (err) {
      toast(err.localized(), true);
    }
  });

  // The panel can borrow the width of the chat: a row of seven branches needs it.
  const stageWideBtn = $("#btn-stage-wide");
  const stageWideOn = () => {
    const workspace = $(".workspace");
    return Boolean(workspace && workspace.classList.contains("stage-wide"));
  };
  function setStageWide(on) {
    const workspace = $(".workspace");
    if (workspace) workspace.classList.toggle("stage-wide", on);
    if (stageWideBtn) stageWideBtn.setAttribute("aria-pressed", on ? "true" : "false");
    try {
      window.localStorage.setItem("lb.stageWide", on ? "1" : "0");
    } catch (err) {
      void err;
    }
    stageSig = "";
    renderOrchestration(state.lastRecord || null);
  }
  const loopBtn = $("#btn-loop-view");
  function setLoops(on) {
    state.showLoops = Boolean(on);
    if (loopBtn) loopBtn.setAttribute("aria-pressed", state.showLoops ? "true" : "false");
    try {
      window.localStorage.setItem("lb.loops", state.showLoops ? "1" : "0");
    } catch (err) {
      void err;
    }
    const overlay = $("#loop-overlay");
    if (overlay) overlay.hidden = !state.showLoops;
    stageSig = "";
    // The gate badges live inside the cards, so the tree is rebuilt rather than
    // reconciled: a reused card would keep its old markup.
    const holder = $("#stage-nodes");
    if (holder) holder.innerHTML = "";
    renderOrchestration(state.lastRecord || null);
  }
  if (loopBtn) {
    loopBtn.addEventListener("click", () => setLoops(!state.showLoops));
    try {
      setLoops(window.localStorage.getItem("lb.loops") === "1");
    } catch (err) {
      void err;
    }
  }

  if (stageWideBtn) {
    stageWideBtn.addEventListener("click", () => setStageWide(!stageWideOn()));
    try {
      setStageWide(window.localStorage.getItem("lb.stageWide") === "1");
    } catch (err) {
      void err;
    }
  }

  // ---------------------------------------------------------------- render record
  function renderRecord(record, options = {}) {
    if (!record) return;
    state.lastRecord = record;
    renderOrchestration(record);
    renderFeed(record);
    renderDocumentAudit(record);
    renderScreening(record);
    renderSources(record);
    renderAgentStates(record);
    renderHitl(record);
    const running = ["PENDING", "RUNNING"].includes(record.status);
    $(".live-dot").classList.toggle("active", running);
    $("#topbar-sub").textContent = running
      ? s("routing")
      : `${state.me ? state.me.username : ""} · ${statusLabel(record.status)}`;

    if (options.placeholder) {
      const bubble = options.placeholder.querySelector(".msg-bubble");
      if (!bubble) return;
      const answer = String(record.final_answer || "");
      const router = record.router || {};
      const nodes = ((record.workflow && record.workflow.children) || []).filter(
        (node) => node.kind === "agent" || node.kind === "synthesis"
      );
      // While streaming, show the deepest node that already has text.
      const live = nodes
        .filter((node) => String(node.output || "").trim().length > 0)
        .sort((a, b) => Number(b.finished_at || 0) - Number(a.finished_at || 0))[0];
      const streamingText = live ? live.output : "";
      const body = options.live
        ? answer || streamingText || `<p class="muted-block">${escapeHtml(s("thinking"))} <span class="typing"><i></i><i></i><i></i></span></p>`
        : answer || `<p class="muted-block">${escapeHtml(statusLabel(record.status))}</p>`;

      if (record.status === "REFUSED") bubble.classList.add("refused");
      if (record.status === "FAILED" || record.status === "UNAUTHORIZED") bubble.classList.add("failed");
      const isHtml = /^\s*<p class="muted-block">/.test(body);
      bubble.innerHTML = `<div class="md">${isHtml ? body : md(body)}</div>`;
      const meta = options.live ? tagsFor(record) : tagsFor(record);
      const metaEl = options.placeholder.querySelector(".msg-meta");
      if (metaEl) metaEl.innerHTML = meta;
      else if (!options.live) {
        const bodyEl = options.placeholder.querySelector(".msg-body");
        const div = document.createElement("div");
        div.className = "msg-meta";
        div.innerHTML = meta;
        bodyEl.appendChild(div);
      }
      if (router.primary_agent && !options.live) {
        const note = document.createElement("div");
        note.className = "msg-meta";
        const reason = state.lang === "fa" ? router.reason_fa : router.reason_en;
        if (reason) {
          note.innerHTML = `<span class="tag">${escapeHtml(s("route"))}: ${escapeHtml(reason)}</span>`;
          options.placeholder.querySelector(".msg-body").appendChild(note);
        }
      }
      if (!options.live) attachAnswerActions(options.placeholder, record);
      const container = $("#messages");
      container.scrollTop = container.scrollHeight;
    }
  }

  function renderAgentStates(record) {
    $$(".agent-card[data-agent]").forEach((card) => {
      card.classList.remove("running", "done");
    });
    const nodes = ((record.workflow && record.workflow.children) || []).filter((n) => n.kind === "agent");
    nodes.forEach((node) => markAgentRunning(node.agent, node.status));
  }

  // ---------------------------------------------------------------- stage
  const stageIndex = {};
  let stageSig = "";

  function stageWidth() {
    // Measure the scroll panel, never the node layer: the layer can be wider
    // than the panel (the row of branches scrolls), so measuring it would feed
    // its own width back into the layout.
    const stage = $("#stage");
    const width = stage && stage.clientWidth ? stage.clientWidth - 14 : 344;
    return Math.max(240, width);
  }

  function stageStatusClass(status) {
    if (status === "WAITING") return "is-waiting";
    if (status === "RUNNING") return "is-running";
    if (status === "PENDING") return "is-pending";
    if (status === "COMPLETED") return "is-done";
    if (status === "FAILED" || status === "CANCELLED") return "is-failed";
    return "is-idle";
  }

  function tierLabel(tier) {
    if (tier === "free") return s("tierFree");
    if (tier === "standard") return s("tierStandard");
    if (tier === "premium" || tier === "deep") return s("tierPremium");
    return tier || "—";
  }

  function clampText(text, max) {
    const value = String(text || "").replace(/\s+/g, " ").trim();
    return value.length > max ? value.slice(0, max - 1) + "…" : value;
  }

  function nodeLabel(node, kind) {
    if (kind === "wave") {
      return state.lang === "fa" ? `موج ${fmtNum(node.wave || 1)}` : `Wave ${fmtNum(node.wave || 1)}`;
    }
    if (kind === "router") return state.lang === "fa" ? "JEV · مسیریاب اصلی" : "JEV · Master Router";
    if (kind === "synthesis") return state.lang === "fa" ? "هماهنگ‌کنندهٔ نهایی" : "Final Orchestrator";
    return state.lang === "fa"
      ? node.label_fa || node.label_en || node.agent || ""
      : node.label_en || node.label_fa || node.agent || "";
  }

  function nodeKindOf(node) {
    if (!node) return "router";
    if (node.kind) return node.kind;
    return "router";
  }

  function nodeSubtitle(node, kind) {
    const fa = state.lang === "fa";
    if (kind === "router") {
      const kids = (node.children || []).filter((child) => child.kind === "agent");
      const working = kids.filter(
        (child) => child.status === "RUNNING" || child.status === "PENDING"
      ).length;
      const done = kids.filter((child) => child.status === "COMPLETED").length;
      if (working) return fa ? `${working} شاخه در حال کار` : `${working} branch(es) working`;
      if (done) return fa ? `${done} شاخه انجام شد` : `${done} branch(es) done`;
      return fa ? `${kids.length} ایجنت آماده` : `${kids.length} agents ready`;
    }
    if (kind === "sub_agent") {
      const job = state.lang === "fa" ? node.job_fa || node.job_en : node.job_en || node.job_fa;
      const output = String(node.output || "").split("\n").find((line) => line.trim());
      if (node.status === "COMPLETED" && output) {
        return clampText(output.replace(/^[-*•]\s*/, ""), 46);
      }
      if (node.status === "RUNNING" || node.status === "PENDING") return clampText(job, 46);
      return clampText(job || statusLabel(node.status), 46);
    }
    const bits = [];
    if (kind === "agent" && Array.isArray(node.waves) && node.waves.length) {
      bits.push(
        state.lang === "fa"
          ? `${fmtNum(node.waves.length)} موج`
          : `${fmtNum(node.waves.length)} wave(s)`
      );
    }
    if (node.tier) bits.push(tierLabel(node.tier));
    const subs = (node.children || []).filter((child) => child.kind === "sub_agent");
    if (subs.length) bits.push(`${fmtNum(subs.length)} ${s("subAgentNode")}`);
    else if (node.team) bits.push(`${fmtNum(node.team)} ${s("subAgentNode")}`);
    if (Number(node.tokens)) bits.push(`${fmtNum(node.tokens)} ${s("tokens")}`);
    if (!bits.length) {
      const steps = Array.isArray(node.steps) ? node.steps : [];
      if (steps.length) bits.push(`${fmtNum(steps.length)} ${s("steps")}`);
    }
    return bits.join(" · ") || statusLabel(node.status);
  }

  /// A specialist that has no node yet: it is part of the command structure, so
  /// it stays on screen, but it carries no run state.
  function ghostAgent(agent, dim) {
    return {
      id: `ghost:${agent.id}`,
      kind: "agent",
      agent: agent.id,
      label_fa: agent.label_fa,
      label_en: agent.label_en,
      icon: agent.icon,
      accent: agent.accent,
      status: "IDLE",
      ghost: true,
      dim,
      team: Array.isArray(agent.sub_agents) ? agent.sub_agents.length : 0,
      waves: [...new Set((agent.sub_agents || []).map((sub) => Number(sub.wave || 1)))].sort(
        (a, b) => a - b
      ),
      children: [],
    };
  }

  function ghostOrchestrator(waiting) {
    return {
      id: "ghost:orchestrator",
      kind: "synthesis",
      label_fa: "هماهنگ‌کنندهٔ نهایی",
      label_en: "Final Orchestrator",
      icon: "spark",
      accent: "#c4b5fd",
      status: waiting ? "WAITING" : "IDLE",
      ghost: true,
      dim: false,
      children: [],
    };
  }

  /// The whole command structure, always: JEV, every specialist this account may
  /// use, then the Final Orchestrator at the bottom. A run fills the nodes it
  /// touches and lets the rest recede — the tree itself never jumps around, so
  /// the shape of the organisation stays readable between requests.
  function displayTree(record) {
    const real = record && record.workflow ? record.workflow : null;
    const realChildren = (real && real.children) || [];
    const byAgent = new Map();
    realChildren.forEach((node) => {
      if (node.kind === "agent") byAgent.set(node.agent, node);
    });
    const involved = byAgent.size > 0;
    // Branches step back only while the work is actually in flight; once the
    // task lands, the whole structure returns and the branches that ran keep
    // their completed marks.
    const working = Boolean(record) && (record.status === "PENDING" || record.status === "RUNNING");
    const children = state.agents.map(
      (agent) => byAgent.get(agent.id) || ghostAgent(agent, involved && working)
    );
    const synth = realChildren.find((node) => node.kind === "synthesis");
    children.push(synth || ghostOrchestrator(involved && working));
    const root = real || {
      id: "root",
      kind: "jev",
      label_fa: "JEV",
      label_en: "JEV",
      status: "IDLE",
    };
    return { root: { ...root, children }, involved };
  }

  /// Layout the command structure the way an org chart reads: JEV on top, the
  /// specialists side by side on one row beneath it, the Final Orchestrator
  /// below them, and each agent's sub-agents stacked under that agent.
  ///
  /// Coordinates are physical pixels. In a right-to-left interface the row is
  /// mirrored, so the first branch sits on the right where the eye starts.
  function stageLayout(view) {
    const root = view.root || {};
    const children = root.children || [];
    const agents = children.filter((node) => node.kind === "agent");
    const synthesis = children.find((node) => node.kind === "synthesis");
    const rtl = document.documentElement.dir === "rtl";
    const panel = stageWidth();
    const pad = 6;
    const gapX = 10;
    const columns = Math.max(agents.length, 1);
    const colW = Math.max(
      112,
      Math.min(170, Math.floor((panel - pad * 2 - gapX * (columns - 1)) / columns))
    );
    const blockW = columns * colW + gapX * (columns - 1);
    const width = Math.max(panel, blockW + pad * 2);
    const startX = Math.round((width - blockW) / 2);
    const colX = (index) => startX + index * (colW + gapX);
    const centre = (index) => colX(index) + colW / 2;
    const mirror = (x, w) => (rtl ? width - x - w : x);
    const mx = (x) => (rtl ? width - x : x);

    const rootH = 62;
    const rootW = Math.min(300, width - pad * 2);
    const agentH = 66;
    const subH = 40;
    const subGap = 7;
    const synthH = 60;
    const synthW = Math.min(320, width - pad * 2);

    const busTop = rootH + 22;
    const agentTop = busTop + 22;

    const entries = [];
    const edges = [];

    entries.push({
      id: root.id || "root",
      node: root,
      kind: "router",
      layout: "band",
      x: mirror((width - rootW) / 2, rootW),
      y: 0,
      w: rootW,
      h: rootH,
      dim: false,
    });

    // JEV -> one bus -> every branch.
    edges.push({
      d: `M${mx(width / 2)},${rootH} L${mx(width / 2)},${busTop}`,
      accent: root.accent || "#7dd3fc",
      active: agents.some((agent) => agent.status === "RUNNING"),
      done: agents.length > 0 && agents.every((agent) => agent.status === "COMPLETED"),
      slim: true,
    });
    if (agents.length > 1) {
      edges.push({
        d: `M${mx(centre(0))},${busTop} L${mx(centre(agents.length - 1))},${busTop}`,
        accent: "#7dd3fc",
        active: agents.some((agent) => agent.status === "RUNNING"),
        slim: true,
      });
    }

    let stackBottom = agentTop + agentH;
    agents.forEach((agent, index) => {
      const x = colX(index);
      const entry = {
        id: agent.id,
        node: agent,
        kind: "agent",
        layout: "column",
        x: mirror(x, colW),
        y: agentTop,
        w: colW,
        h: agentH,
        dim: Boolean(agent.ghost && agent.dim),
      };
      entries.push(entry);
      edges.push({
        d: `M${mx(centre(index))},${busTop} L${mx(centre(index))},${agentTop}`,
        accent: agent.accent || "#7dd3fc",
        active: agent.status === "RUNNING" || agent.status === "PENDING",
        done: agent.status === "COMPLETED",
        failed: ["FAILED", "CANCELLED", "BLOCKED"].includes(agent.status),
      });

      const subs = (agent.children || []).filter((child) => child.kind === "sub_agent");
      const subX = x + 7;
      const subW = colW - 14;
      // Sub-agents run in waves (Ingest/Search → Analyze/Verify → Stress-test →
      // Gate). They are drawn in those waves, each under a small wave rule, so a
      // branch reads as a pipeline instead of a pile.
      const waves = new Map();
      subs.forEach((sub) => {
        const wave = Number(sub.wave || 1) || 1;
        if (!waves.has(wave)) waves.set(wave, []);
        waves.get(wave).push(sub);
      });
      const waveKeys = [...waves.keys()].sort((a, b) => a - b);
      let subY = agentTop + agentH + 14;
      const stackTop = subY;
      let chips = 0;
      waveKeys.forEach((wave) => {
        if (waveKeys.length > 1) {
          entries.push({
            id: `wave:${agent.id}:${wave}`,
            kind: "wave",
            layout: "wave",
            node: { wave, count: waves.get(wave).length, status: "IDLE" },
            x: mirror(subX, subW),
            y: subY,
            w: subW,
            h: 14,
            dim: false,
          });
          subY += 16;
        }
        waves.get(wave).forEach((sub) => {
          entries.push({
            id: sub.id,
            node: sub,
            kind: "sub_agent",
            layout: "chip",
            x: mirror(subX, subW),
            y: subY,
            w: subW,
            h: subH,
            dim: false,
          });
          edges.push({
            d: `M${mx(centre(index))},${chips === 0 ? agentTop + agentH : subY - subGap} L${mx(centre(index))},${subY}`,
            accent: agent.accent || "#7dd3fc",
            active: sub.status === "RUNNING" || sub.status === "PENDING",
            done: sub.status === "COMPLETED",
            failed: ["FAILED", "CANCELLED"].includes(sub.status),
            slim: true,
          });
          subY += subH + subGap;
          chips += 1;
        });
        subY += 3;
      });
      const bottom = subs.length ? subY - subGap : agentTop + agentH;
      stackBottom = Math.max(stackBottom, bottom, stackTop);
    });

    if (synthesis) {
      const synthBus = Math.max(stackBottom, agentTop + agentH) + 26;
      const synthTop = synthBus + 22;
      // Every branch feeds the orchestrator: one bus, one entry point.
      if (agents.length > 1) {
        edges.push({
          d: `M${mx(centre(0))},${synthBus} L${mx(centre(agents.length - 1))},${synthBus}`,
          accent: "#c4b5fd",
          active: synthesis.status === "RUNNING",
          done: synthesis.status === "COMPLETED",
          waiting: synthesis.status === "WAITING",
          slim: true,
        });
      }
      agents.forEach((agent, index) => {
        const bottom = Math.max(
          agentTop + agentH,
          entries
            .filter((entry) => entry.kind === "sub_agent")
            .filter((entry) => (agent.children || []).some((child) => child.id === entry.id))
            .reduce((max, entry) => Math.max(max, entry.y + entry.h), 0)
        );
        edges.push({
          d: `M${mx(centre(index))},${bottom} L${mx(centre(index))},${synthBus}`,
          accent: "#c4b5fd",
          active: synthesis.status === "RUNNING",
          done: agent.status === "COMPLETED",
          waiting: synthesis.status === "WAITING",
          slim: true,
        });
      });
      edges.push({
        d: `M${mx(width / 2)},${synthBus} L${mx(width / 2)},${synthTop}`,
        accent: "#c4b5fd",
        active: synthesis.status === "RUNNING",
        done: synthesis.status === "COMPLETED",
        waiting: synthesis.status === "WAITING",
      });
      entries.push({
        id: synthesis.id,
        node: synthesis,
        kind: "synthesis",
        layout: "band",
        x: mirror((width - synthW) / 2, synthW),
        y: synthTop,
        w: synthW,
        h: synthH,
        dim: false,
      });
      stackBottom = synthTop + synthH;
    }

    return { entries, edges, width, height: stackBottom + 12, spine: null };
  }

  function renderStageMeta(record) {
    const box = $("#stage-tiers");
    const costBox = $("#stage-cost");
    if (!box) return;
    const tiers = (record && record.tiers) || {};
    const counts = {};
    Object.values(tiers).forEach((tier) => {
      const key = String(tier || "");
      if (!key) return;
      counts[key] = (counts[key] || 0) + 1;
    });
    const order = ["free", "standard", "deep"];
    box.innerHTML = order
      .filter((tier) => counts[tier])
      .map(
        (tier) =>
          `<span class="tchip t-${tier}"><svg><use href="#i-coin"/></svg>${escapeHtml(tierLabel(tier))}<b>${fmtNum(counts[tier])}</b></span>`
      )
      .join("");
    if (!costBox) return;
    const usage = (record && record.usage) || {};
    const tokens = Number(usage.total_tokens || 0);
    const cost = Number(usage.cost_usd || 0);
    costBox.innerHTML =
      tokens || cost
        ? `<span class="tchip"><svg><use href="#i-coin"/></svg>${cost > 0 ? "$" + cost.toFixed(4) : "$0"}</span>` +
          `<span class="tchip muted">${fmtNum(tokens)} ${escapeHtml(s("tokens"))}</span>`
        : "";
  }

  /// The four stages of the Final Orchestrator, live. The stage chips are the
  /// bottom anchor of the architecture, so they are always shown — idle before a
  /// run, filling in as the run reaches them.
  function renderStageChips(record) {
    const box = $("#stage-stages");
    if (!box) return;
    const fa = state.lang === "fa";
    const idle = [
      ["conflict", fa ? "حل تعارض" : "Conflict"],
      ["citation", fa ? "استناد و نسخ" : "Citation"],
      ["synthesis", fa ? "جمع‌بندی" : "Synthesis"],
      ["publish", fa ? "انتشار" : "Publish"],
    ];
    const live = Array.isArray(record && record.stages) ? record.stages : [];
    const byId = {};
    live.forEach((stage) => {
      byId[stage.id] = stage;
    });
    box.innerHTML = idle
      .map(([id, label], index) => {
        const stage = byId[id];
        const status = stage ? String(stage.status || "").toLowerCase() : "idle";
        const detail = stage && stage.detail ? stage.detail : "";
        return `<span class="stage-chip s-${escapeHtml(status === "running" ? "running" : status === "completed" ? "done" : "idle")}"
            style="--i:${index}" title="${escapeHtml(detail)}">
            <b>${index + 1}</b><span>${escapeHtml(label)}</span>
            ${status === "running" ? '<i class="stage-pulse" aria-hidden="true"></i>' : ""}
          </span>`;
      })
      .join('<span class="stage-arrow" aria-hidden="true">›</span>');
  }

  function nodeAccent(node, kind) {
    return (
      node.accent ||
      (kind === "router" ? "#7dd3fc" : kind === "synthesis" ? "#c4b5fd" : "#94a3b8")
    );
  }

  /// The classes of one card, in one place, so an in-place refresh and a fresh
  /// render can never disagree.
  function gateBadge(node, kind) {
    // Only meaningful while the loop overlay is on: the two human gates belong
    // to due diligence (deal-breaker) and to the orchestrator (sign-off).
    if (!state.showLoops) return "";
    const agent = kind === "agent" ? node.agent : "";
    if (agent === "due_diligence") {
      return '<span class="onode-gate" title="HITL 1 — معامله‌شکن">HITL ۱</span>';
    }
    if (kind === "synthesis") {
      return '<span class="onode-gate" title="HITL 2 — امضای وکیل">HITL ۲</span>';
    }
    return "";
  }

  function nodeClass(entry) {
    const { node, kind, id } = entry;
    const kindClass = kind === "sub_agent" ? "sub" : kind;
    return `onode onode-${kindClass} ${stageStatusClass(node.status)}${
      state.selectedNode === id ? " is-selected" : ""
    }${node.ghost ? " is-ghost" : ""}${entry.dim ? " is-dim" : ""}`;
  }

  function nodeMarkup(entry, index) {
    const { node, kind, x, y, w, h, id } = entry;
    if (kind === "wave") {
      return `<span class="onode-wave" data-node-id="${escapeHtml(id)}" data-kind="wave"
          style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;--i:${index}">
          <i aria-hidden="true"></i><b>${escapeHtml(nodeLabel(node, kind))}</b>
          <em>${fmtNum(node.count || 0)}</em>
        </span>`;
    }
    const accent = nodeAccent(node, kind);
    const icon = iconId(
      kind === "router" ? "route" : kind === "synthesis" ? "spark" : node.icon || "spark"
    );
    const label = nodeLabel(node, kind);
    const sub = nodeSubtitle(node, kind);
    const kindClass = kind === "sub_agent" ? "sub" : kind;
    return `<button type="button" class="${nodeClass(entry)}${entry.layout ? ` onode-${entry.layout}` : ""}"
        data-node-id="${escapeHtml(id)}" data-kind="${escapeHtml(kind)}"${node.ghost ? ' data-ghost="1" tabindex="-1"' : ""}
        style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;--accent:${accent};--i:${index}">
        <span class="onode-halo" aria-hidden="true"></span>
        <span class="onode-icon"><svg><use href="#${icon}"/></svg></span>
        <span class="onode-body">
          <strong>${escapeHtml(label)}</strong>
          <small>${escapeHtml(sub)}</small>
        </span>
        <span class="onode-state" aria-hidden="true"></span>
        ${gateBadge(node, kind)}
      </button>`;
  }

  /// Keep the cards that are already on screen. A new branch is inserted where
  /// it belongs and animates in; a card whose status changed is only re-classed,
  /// so the halo, the sheen and the entrance never restart mid-run.
  function reconcileStage(holder, entries) {
    const existing = new Map();
    [...holder.children].forEach((el) => {
      if (el.dataset && el.dataset.nodeId) existing.set(el.dataset.nodeId, el);
    });
    const ordered = entries.map((entry, index) => {
      let el = existing.get(entry.id);
      if (!el) {
        const shell = document.createElement("div");
        shell.innerHTML = nodeMarkup(entry, index);
        el = shell.firstElementChild;
        return { el, fresh: true };
      }
      el.style.left = `${entry.x}px`;
      el.style.top = `${entry.y}px`;
      el.style.width = `${entry.w}px`;
      el.style.height = `${entry.h}px`;
      el.style.setProperty("--accent", nodeAccent(entry.node, entry.kind));
      el.style.setProperty("--i", String(index));
      const cls = nodeClass(entry) + (entry.layout ? ` onode-${entry.layout}` : "");
      if (el.className !== cls) el.className = cls;
      const strong = el.querySelector("strong");
      const label = nodeLabel(entry.node, entry.kind);
      if (strong && strong.textContent !== label) strong.textContent = label;
      const small = el.querySelector("small");
      const sub = nodeSubtitle(entry.node, entry.kind);
      if (small && small.textContent !== sub) small.textContent = sub;
      return { el, fresh: false };
    });
    // Insert only the new cards, each before the element that follows it.
    let anchor = null;
    for (let index = ordered.length - 1; index >= 0; index -= 1) {
      const { el, fresh } = ordered[index];
      if (fresh) holder.insertBefore(el, anchor);
      anchor = el;
    }
    [...holder.children].forEach((el) => {
      if (!entries.some((entry) => entry.id === el.dataset.nodeId)) el.remove();
    });
  }

  function renderOrchestration(record) {
    const svg = $("#stage-edges");
    const holder = $("#stage-nodes");
    const empty = $("#graph-empty");
    if (!svg || !holder) return;
    // The tree is the organisation, not just this run: JEV at the top, every
    // specialist below it, the Final Orchestrator at the bottom. A run fills the
    // branches that are working and lets the others recede.
    const view = displayTree(record);
    const children = view.root.children || [];
    renderStageMeta(record);
    renderStageChips(record);
    const overlay = $("#loop-overlay");
    if (overlay) overlay.hidden = !state.showLoops;
    const stageEl = $(".stage");
    if (stageEl) stageEl.classList.toggle("is-live", Boolean(view.involved));
    if (!children.length) {
      stageSig = "";
      Object.keys(stageIndex).forEach((key) => delete stageIndex[key]);
      svg.innerHTML = "";
      holder.innerHTML = "";
      holder.style.height = "0px";
      holder.style.width = "";
      if (empty) empty.hidden = false;
      return;
    }
    if (empty) empty.hidden = true;
    const layout = stageLayout(view);
    // The signature is the *shape* of the tree, not its state: when only a
    // status changes, the nodes stay mounted and the change animates in place
    // (halo on, dot green, subtitle text) instead of replaying every entrance.
    const signature = layout.entries
      .map((entry) => `${entry.id}:${entry.dim ? 1 : 0}`)
      .join("|");
    if (signature === stageSig) {
      refreshStageText(record, layout);
      renderPanel(true);
      return;
    }
    stageSig = signature;
    Object.keys(stageIndex).forEach((key) => delete stageIndex[key]);
    layout.entries.forEach((entry) => {
      stageIndex[entry.id] = entry;
    });
    holder.style.height = `${layout.height}px`;
    holder.style.width = `${layout.width}px`;
    reconcileStage(holder, layout.entries);
    const parts = layout.spine
      ? [`<path class="stage-spine" d="${layout.spine}"/>`]
      : [];
    layout.edges.forEach((edge, index) => {
      const cls = ["stage-edge", edge.slim ? "slim" : "", edge.active ? "active" : "", edge.done ? "done" : "", edge.failed ? "failed" : "", edge.waiting ? "waiting" : ""]
        .filter(Boolean)
        .join(" ");
      parts.push(
        `<path class="${cls}" style="--edge-accent:${edge.accent};--edge-delay:${index * 60}ms" d="${edge.d}"/>`
      );
      if (edge.active) {
        parts.push(
          `<circle class="stage-comet" data-edge="${index}" r="2.6" style="--edge-accent:${edge.accent}"><animateMotion dur="1.7s" repeatCount="indefinite" path="${edge.d}"/></circle>`,
          `<circle class="stage-comet trail" data-edge="${index}" data-trail="1" r="1.5" style="--edge-accent:${edge.accent}"><animateMotion dur="1.7s" begin="-0.35s" repeatCount="indefinite" path="${edge.d}"/></circle>`
        );
      }
    });
    svg.setAttribute("viewBox", `0 0 ${layout.width} ${layout.height}`);
    svg.setAttribute("width", String(layout.width));
    svg.setAttribute("height", String(layout.height));
    svg.innerHTML = parts.join("");
    renderPanel(true);
  }

  /// Put a comet (and its trailing spark) on the edge at `index`.
  function sparkOnEdge(svg, index, edge) {
    const ns = "http://www.w3.org/2000/svg";
    [[2.6, "0s", false], [1.5, "-0.35s", true]].forEach(([radius, begin, trail]) => {
      const dot = document.createElementNS(ns, "circle");
      dot.setAttribute("class", trail ? "stage-comet trail" : "stage-comet");
      dot.setAttribute("data-edge", String(index));
      if (trail) dot.setAttribute("data-trail", "1");
      dot.setAttribute("r", String(radius));
      dot.style.setProperty("--edge-accent", edge.accent);
      const motion = document.createElementNS(ns, "animateMotion");
      motion.setAttribute("dur", "1.7s");
      if (begin !== "0s") motion.setAttribute("begin", begin);
      motion.setAttribute("repeatCount", "indefinite");
      motion.setAttribute("path", edge.d);
      dot.appendChild(motion);
      svg.appendChild(dot);
    });
  }

  /// Update the tier/token captions of existing nodes without touching the DOM
  /// structure (keeps the running animations alive between SSE snapshots).
  function refreshStageText(record, layout) {
    const holder = $("#stage-nodes");
    if (!holder) return;
    layout.entries.forEach((entry) => {
      if (entry.kind === "wave") return;
      const el = holder.querySelector(`[data-node-id="${entry.id}"]`);
      if (!el) return;
      const kindClass = entry.kind === "sub_agent" ? "sub" : entry.kind;
      const cls = `onode onode-${kindClass} ${stageStatusClass(entry.node.status)}${
        state.selectedNode === entry.id ? " is-selected" : ""
      }${entry.node.ghost ? " is-ghost" : ""}${entry.dim ? " is-dim" : ""}${
        entry.layout ? ` onode-${entry.layout}` : ""
      }`;
      if (el.className !== cls) el.className = cls;
      const small = el.querySelector("small");
      if (small && small.textContent !== nodeSubtitle(entry.node, entry.kind)) {
        small.textContent = nodeSubtitle(entry.node, entry.kind);
      }
    });
    const svg = $("#stage-edges");
    if (svg) {
      const paths = svg.querySelectorAll(".stage-edge");
      layout.edges.forEach((edge, index) => {
        const path = paths[index];
        if (!path) return;
        const wanted = [
          "stage-edge",
          edge.slim ? "slim" : "",
          edge.active ? "active" : "",
          edge.done ? "done" : "",
          edge.failed ? "failed" : "",
          edge.waiting ? "waiting" : "",
        ]
          .filter(Boolean)
          .join(" ");
        if (path.getAttribute("class") !== wanted) path.setAttribute("class", wanted);
        // A branch that starts later must get its spark, and one that finishes
        // must lose it: the comets follow the state, not only the layout.
        const spark = svg.querySelector(`.stage-comet[data-edge="${index}"]:not([data-trail])`);
        if (edge.active && !spark) {
          sparkOnEdge(svg, index, edge);
        } else if (!edge.active && spark) {
          svg.querySelectorAll(`.stage-comet[data-edge="${index}"]`).forEach((el) => el.remove());
        }
      });
    }
  }

  function refreshSelection() {
    $$(".onode").forEach((el) => {
      el.classList.toggle("is-selected", el.dataset.nodeId === state.selectedNode);
    });
  }

  function findNode(record, id) {
    const root = record && record.workflow ? record.workflow : null;
    if (!root) return null;
    const walk = (node) => {
      if (!node) return null;
      if (node.id === id) return node;
      const kids = node.children || [];
      for (const kid of kids) {
        const hit = walk(kid);
        if (hit) return hit;
      }
      return null;
    };
    if (id === "root") return root;
    return walk(root);
  }

  // ---------------------------------------------------------------- node panel
  function nodeRecord(nodeId) {
    return findNode(state.lastRecord, nodeId);
  }

  function openNode(nodeId) {
    if (!nodeRecord(nodeId)) return;
    state.selectedNode = nodeId;
    state.nodeTab = "thoughts";
    refreshSelection();
    renderPanel();
    const panel = $("#node-panel");
    if (!panel) return;
    panel.hidden = false;
    requestAnimationFrame(() => panel.classList.add("open"));
  }

  function closeNode() {
    const panel = $("#node-panel");
    if (!panel) return;
    panel.classList.remove("open");
    state.selectedNode = null;
    refreshSelection();
    setTimeout(() => {
      if (!state.selectedNode) panel.hidden = true;
    }, 240);
  }

  function nodeDuration(node) {
    const start = Number(node.started_at || 0);
    if (!start) return "—";
    const end = Number(node.finished_at || 0) || Date.now();
    const secs = Math.max(0, (end - start) / 1000);
    return secs < 10 ? `${secs.toFixed(1)}s` : `${Math.round(secs)}s`;
  }

  // Names of the privacy categories, in both languages.
  const PRIVACY_LABELS = {
    fa: {
      secret: "کلید یا گذرواژه",
      email: "رایانامه",
      url: "نشانی وب",
      iban: "شمارهٔ شبا",
      card: "شمارهٔ کارت",
      phone: "شمارهٔ تماس",
      national_id: "کد ملی",
      postal_code: "کد پستی",
      case_number: "شمارهٔ پرونده",
      address: "نشانی",
      person: "نام شخص",
      organisation: "نام سازمان",
      date_of_birth: "تاریخ تولد",
      digits: "رشتهٔ رقم",
    },
    en: {
      secret: "secret",
      email: "email",
      url: "URL",
      iban: "IBAN",
      card: "card",
      phone: "phone",
      national_id: "national ID",
      postal_code: "postal code",
      case_number: "case number",
      address: "address",
      person: "person",
      organisation: "organisation",
      date_of_birth: "date of birth",
      digits: "digit run",
    },
  };

  const LEVEL_LABELS = {
    fa: { off: "خاموش", balanced: "متعادل", strict: "سخت‌گیرانه", enforce: "الزامی" },
    en: { off: "off", balanced: "balanced", strict: "strict", enforce: "enforce" },
  };

  function privacyLabel(category) {
    const table = PRIVACY_LABELS[state.lang] || PRIVACY_LABELS.fa;
    return table[category] || category;
  }

  function levelLabel(level) {
    const table = LEVEL_LABELS[state.lang] || LEVEL_LABELS.fa;
    return table[level] || level || "—";
  }

  /// The categories of one report as short chips.
  function privacyChips(report) {
    const list = Array.isArray((report || {}).categories) ? report.categories : [];
    return list
      .filter((item) => Number(item.count) > 0)
      .map(
        (item) =>
          `<span class="pchip">${escapeHtml(privacyLabel(item.category))}<b>${fmtNum(item.count)}</b></span>`
      )
      .join("");
  }

  function panelPrivacy(node) {
    const report = node.privacy || {};
    const html = [];
    html.push(`<div class="np-hint">${escapeHtml(s("privacyHint"))}</div>`);
    if (!report.mode || report.mode === "off") {
      html.push(`<p class="muted-block">${escapeHtml(s("privacyOff"))}</p>`);
      return html.join("");
    }
    html.push(
      `<div class="privacy-head"><span class="privacy-level">${escapeHtml(s("privacyMode"))}: ${escapeHtml(
        levelLabel(report.mode)
      )}</span><span class="privacy-meta">${fmtNum(Number(report.total || 0))} ${escapeHtml(
        s("privacyRemoved")
      )}</span></div>`
    );
    const chips = privacyChips(report);
    html.push(chips ? `<div class="pchips">${chips}</div>` : `<p class="muted-block">${escapeHtml(s("privacyOff"))}</p>`);
    if (report.blocked) {
      html.push(
        `<div class="np-warn"><svg><use href="#i-shield"/></svg>${escapeHtml(
          s("privacyBlocked")
        )} <code>${escapeHtml(String(report.blocked))}</code></div>`
      );
    }
    html.push(
      `<dl class="np-meta"><div><dt>${escapeHtml(s("privacyRemoved"))}</dt><dd>${fmtNum(
        Number(report.total || 0)
      )}</dd></div><div><dt>in / out</dt><dd>${fmtNum(Number(report.chars_in || 0))} / ${fmtNum(
        Number(report.chars_out || 0)
      )}</dd></div></dl>`
    );
    return html.join("");
  }

  function thoughtSource(source) {
    if (source === "model") return { icon: "i-brain", label: state.lang === "fa" ? "مدل" : "Model" };
    if (source === "memory") return { icon: "i-memory", label: state.lang === "fa" ? "حافظه" : "Memory" };
    if (source === "router") return { icon: "i-route", label: state.lang === "fa" ? "مسیریاب" : "Router" };
    return { icon: "i-bolt", label: state.lang === "fa" ? "موتور" : "Engine" };
  }

  function collectThoughts(node) {
    const rows = [];
    (node.thoughts || []).forEach((thought) => {
      const text = String(thought.text || "").trim();
      if (text) rows.push({ source: thought.source || "engine", text, at: thought.at });
    });
    const single = String(node.thought || "").trim();
    if (single && !rows.some((row) => row.text === single)) {
      rows.push({ source: "model", text: single, at: node.finished_at });
    }
    return rows;
  }

  function panelThoughts(node) {
    const rows = collectThoughts(node);
    const html = [];
    if (node.status === "RUNNING" || node.status === "PENDING") {
      html.push(
        `<div class="tp-live"><span class="typing"><i></i><i></i><i></i></span>${escapeHtml(
          state.lang === "fa" ? "در حال اندیشیدن…" : "thinking…"
        )}</div>`
      );
    }
    if (!rows.length && !["RUNNING", "PENDING"].includes(node.status)) {
      html.push(`<p class="muted-block">${escapeHtml(s("noThoughts"))}</p>`);
    }
    html.push(
      rows
        .map((row, index) => {
          const meta = thoughtSource(row.source);
          return `<div class="tp-row" style="--d:${index * 55}ms">
            <span class="tp-source"><svg><use href="#${meta.icon}"/></svg></span>
            <div class="tp-content">
              <span class="tp-tag">${escapeHtml(meta.label)}</span>
              <p>${escapeHtml(row.text)}</p>
            </div>
          </div>`;
        })
        .join("")
    );
    return html.join("");
  }

  function panelReport(node) {
    const html = [];
    if (node.error) {
      html.push(`<div class="np-error"><strong>${escapeHtml(state.lang === "fa" ? "خطا" : "Error")}</strong><p>${escapeHtml(node.error)}</p></div>`);
    }
    if (node.summary) {
      html.push(`<div class="np-summary">${escapeHtml(node.summary)}</div>`);
    }
    const output = String(node.output || "").trim();
    if (output) html.push(`<div class="np-md md">${md(output)}</div>`);
    else if (!node.error)
      html.push(
        `<p class="muted-block">${escapeHtml(
          state.lang === "fa" ? "هنوز گزارشی ثبت نشده است." : "No report has been written yet."
        )}</p>`
      );
    if (node.raw_output && String(node.raw_output).trim() !== output) {
      html.push(`<details class="np-raw"><summary>${escapeHtml(state.lang === "fa" ? "خروجی خام" : "Raw output")}</summary><pre>${escapeHtml(node.raw_output)}</pre></details>`);
    }
    return html.join("");
  }

  function panelMemory(node) {
    const lessons = Array.isArray(node.memory) ? node.memory : [];
    const html = [];
    html.push(`<div class="np-hint">${escapeHtml(s("memoryForNode"))}</div>`);
    if (!lessons.length) {
      html.push(`<p class="muted-block">${escapeHtml(s("memoryEmpty"))}</p>`);
    } else {
      html.push(
        lessons
          .map(
            (lesson) =>
              `<div class="lesson-card in-panel">
                <span class="lesson-icon"><svg><use href="#i-memory"/></svg></span>
                <div><p>${escapeHtml(lesson.text || "")}</p>
                <small>${escapeHtml(lesson.global ? s("houseRule") : s("myRule"))}</small></div>
              </div>`
          )
          .join("")
      );
    }
    return html.join("");
  }

  function panelModel(node) {
    const rows = [
      [s("model"), node.model || "—"],
      [s("model"), node.tier ? tierLabel(node.tier) : "—"],
      [s("provider"), node.provider ? node.provider : "—"],
      [s("tokens"), node.tokens ? fmtNum(node.tokens) : "—"],
      ["$", node.cost_usd ? Number(node.cost_usd).toFixed(5) : "0"],
      [s("elapsed"), nodeDuration(node)],
      [s("status"), statusLabel(node.status)],
      [s("requestedBy"), node.requested_by || "—"],
    ];
    if (node.privacy && Number((node.privacy || {}).total) > 0) {
      rows.push([
        s("privacy"),
        (node.privacy.categories || [])
          .filter((item) => Number(item.count) > 0)
          .map((item) => `${privacyLabel(item.category)} ×${fmtNum(item.count)}`)
          .join(" · "),
      ]);
    }
    if ((node.privacy || {}).blocked) {
      rows.push([s("privacyBlocked"), String(node.privacy.blocked)]);
    }
    if (Array.isArray(node.steps) && node.steps.length) {
      const done = Number(node.steps_done || (node.status === "COMPLETED" ? node.steps.length : 0));
      rows.push([
        s("steps"),
        node.steps
          .map((step, index) => `${index < done ? "✓" : "•"} ${stepLabel(step)}`)
          .join(" · "),
      ]);
    }
    return `<dl class="np-meta">${rows
      .map(
        ([key, value]) =>
          `<div><dt>${escapeHtml(key)}</dt><dd>${escapeHtml(String(value))}</dd></div>`
      )
      .join("")}</dl>`;
  }

  function renderPanel(silent) {
    const panel = $("#node-panel");
    if (!panel || !state.selectedNode) return;
    const node = nodeRecord(state.selectedNode);
    if (!node) {
      closeNode();
      return;
    }
    const entry = stageIndex[state.selectedNode];
    const kind = entry ? entry.kind : nodeKindOf(node);
    const accent = node.accent || (kind === "router" ? "#7dd3fc" : kind === "synthesis" ? "#c4b5fd" : "#94a3b8");
    const icon = iconId(kind === "router" ? "route" : kind === "synthesis" ? "spark" : node.icon || "spark");
    const kindLabel = {
      router: s("routerNode"),
      agent: s("agentNode"),
      sub_agent: s("subAgentNode"),
      synthesis: s("synthesisNode"),
    }[kind] || kind;
    const title = nodeLabel(node, kind);
    const privacyCount = Array.isArray((node.privacy || {}).categories)
      ? node.privacy.categories.filter((item) => Number(item.count) > 0).length
      : 0;
    const counts = {
      thoughts: collectThoughts(node).length,
      memory: (node.memory || []).length,
      privacy: privacyCount,
    };
    const tabs = [
      ["thoughts", s("thoughts"), counts.thoughts],
      ["report", s("report"), 0],
      ["privacy", s("privacyTab"), counts.privacy],
      ["memory", s("memory"), counts.memory],
      ["model", s("model"), 0],
    ];
    const bodyFor = (tab) => {
      if (tab === "report") return panelReport(node);
      if (tab === "privacy") return panelPrivacy(node);
      if (tab === "memory") return panelMemory(node);
      if (tab === "model") return panelModel(node);
      return panelThoughts(node);
    };
    // Only rebuild the body when the underlying content actually changed, so
    // reading a node's reasoning is not interrupted by live snapshots.
    const signature = `${state.selectedNode}|${state.nodeTab}|${node.status}|${counts.thoughts}|${String(node.output || "").length}|${counts.memory}|${counts.privacy}|${Number(node.tokens || 0)}`;
    if (silent && panel.dataset.signature === signature) return;
    const body = bodyFor(state.nodeTab);
    const canTeach = kind === "agent" || kind === "sub_agent" || kind === "router";
    const teachAgentId = kind === "sub_agent" ? node.agent : kind === "router" ? ((state.lastRecord || {}).router || {}).primary_agent : node.agent;
    $(".np-title").innerHTML = `
      <span class="np-icon" style="--accent:${accent}"><svg><use href="#${icon}"/></svg></span>
      <span class="np-title-text">
        <strong>${escapeHtml(title)}</strong>
        <small>${escapeHtml(kindLabel)} · ${escapeHtml(statusLabel(node.status))} · ${escapeHtml(nodeDuration(node))}</small>
      </span>
      ${node.tier ? `<span class="tchip t-${node.tier === "premium" ? "deep" : node.tier}">${escapeHtml(tierLabel(node.tier))}</span>` : ""}`;
    $("#np-tabs").innerHTML = tabs
      .map(
        ([key, label, count]) =>
          `<button type="button" class="np-tab${state.nodeTab === key ? " active" : ""}" data-np-tab="${key}">${escapeHtml(label)}${
            count ? `<span class="np-count">${fmtNum(count)}</span>` : ""
          }</button>`
      )
      .join("");
    $("#np-body").innerHTML = `${body}${
      canTeach && teachAgentId
        ? `<button type="button" class="btn btn-ghost np-teach" data-teach="${escapeHtml(
             teachAgentId
           )}" data-teach-sub="${escapeHtml(kind === "sub_agent" ? node.sub_agent || "" : "")}">
             <svg><use href="#i-teach"/></svg>${escapeHtml(s("teachAgent"))}
           </button>`
        : ""
    }`;
    panel.dataset.signature = signature;
    if (state.nodeTab === "thoughts" && !silent) {
      const bodyEl = $("#np-body");
      if (bodyEl) bodyEl.scrollTop = 0;
    }
  }

  $("#np-close").addEventListener("click", closeNode);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && state.selectedNode) closeNode();
  });
  $("#node-panel").addEventListener("click", (event) => {
    const tab = event.target.closest("[data-np-tab]");
    if (tab) {
      state.nodeTab = tab.dataset.npTab;
      renderPanel();
      return;
    }
    const teach = event.target.closest("[data-teach]");
    if (teach) {
      openFeedback(state.lastRecord, teach.dataset.teach, teach.dataset.teachSub || "");
    }
  });
  $("#stage-nodes").addEventListener("click", (event) => {
    const el = event.target.closest(".onode");
    if (!el) return;
    openNode(el.dataset.nodeId);
  });

  // The tree is laid out in pixels, so a width change means a new layout.
  let resizeTimer = 0;
  window.addEventListener("resize", () => {
    window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(() => {
      if (!state.lastRecord) return;
      stageSig = "";
      renderOrchestration(state.lastRecord);
    }, 160);
  });

  function stepLabel(step) {
    const dict = {
      fa: {
        frame: "چارچوب‌بندی پرسش",
        retrieve: "بازیابی منبع",
        analyse: "تحلیل حقوقی",
        verify: "راستی‌آزمایی",
        cite: "استناد",
        read: "خواندن سند",
        classify: "طبقه‌بندی بندها",
        redline: "پیشنهاد اصلاح",
        inventory: "فهرست‌برداری اسناد",
        extract: "استخراج واقعیت",
        crosscheck: "تطبیق متقابل",
        report: "تهیهٔ نقشهٔ شواهد",
        screen: "کنترل فهرست‌ها",
        assess: "ارزیابی ریسک",
        decide: "تصمیم پیشنهادی",
        document: "مستندسازی",
        outline: "طرح ساختار",
        draft: "نگارش",
        checklist: "کنترل چک‌لیست",
        finalise: "نهایی‌سازی",
        map: "نقشهٔ دعاوی",
        strategy: "راهبرد",
        prepare: "آماده‌سازی",
        fetch: "بازیابی وب",
        merge: "تلفیق یافته‌ها",
        deliver: "تحویل",
      },
      en: {
        frame: "Framing the question",
        retrieve: "Retrieving source",
        analyse: "Legal analysis",
        verify: "Verification",
        cite: "Citations",
        read: "Reading the document",
        classify: "Classifying clauses",
        redline: "Proposing redlines",
        inventory: "Inventorying documents",
        extract: "Extracting facts",
        crosscheck: "Cross-checking",
        report: "Evidence map",
        screen: "Screening lists",
        assess: "Risk assessment",
        decide: "Recommended decision",
        document: "Documenting",
        outline: "Outlining",
        draft: "Drafting",
        checklist: "Checklist",
        finalise: "Finalising",
        map: "Mapping claims",
        strategy: "Strategy",
        prepare: "Preparation",
        fetch: "Web retrieval",
        merge: "Merging findings",
        deliver: "Delivery",
      },
    };
    return (dict[state.lang] || dict.en)[step] || step;
  }

  function renderFeed(record) {
    const feed = $("#live-feed");
    if (!feed) return;
    const items = [];
    const router = record.router || {};
    if (router.primary_agent) {
      const primary = agentLabel(agentById(router.primary_agent)) || router.primary_agent;
      const reason = state.lang === "fa" ? router.reason_fa : router.reason_en;
      items.push(`
        <div class="feed-item done">
          <span class="dot"></span>
          <div><strong>${escapeHtml(s("route"))}</strong> → ${escapeHtml(primary)}
          <small>${escapeHtml(reason || "")}${router.confidence ? ` · ${Math.round(Number(router.confidence) * 100)}%` : ""}</small></div>
        </div>`);
    }
    if (record.scope && record.scope.decision && record.scope.decision !== "legal") {
      items.push(`
        <div class="feed-item ${record.status === "REFUSED" ? "failed" : "done"}">
          <span class="dot"></span>
          <div><strong>${escapeHtml(s("scopeRefused"))}</strong><small>${escapeHtml(record.scope.category || "")}</small></div>
        </div>`);
    }
    const nodes = ((record.workflow && record.workflow.children) || []).filter(
      (n) => n.kind === "agent" || n.kind === "synthesis"
    );
    nodes.forEach((node) => {
      const cls =
        node.status === "RUNNING" || node.status === "PENDING"
          ? "running"
          : node.status === "COMPLETED"
          ? "done"
          : "failed";
      const label =
        node.kind === "synthesis"
          ? state.lang === "fa"
            ? "تلفیق و جمع‌بندی"
            : "Synthesis"
          : agentLabel(agentById(node.agent)) || node.label_fa || node.agent;
      const steps = Array.isArray(node.steps) ? node.steps : [];
      const stepsDone = Number(node.steps_done || (cls === "done" ? steps.length : 0));
      const stepText = steps.length ? ` · ${stepLabel(steps[Math.min(stepsDone, steps.length - 1)])}` : "";
      const error = node.error ? ` — ${escapeHtml(node.error)}` : "";
      items.push(`
        <div class="feed-item ${cls}">
          <span class="dot"></span>
          <div><strong>${escapeHtml(label)}</strong> · ${escapeHtml(statusLabel(node.status))}${escapeHtml(stepText)}
          <small>${escapeHtml(node.summary || "")}${error}</small></div>
        </div>`);
      // Sub-agent traffic is shown inline so the collaboration is legible
      // without opening the tree.
      (node.children || [])
        .filter((child) => child.kind === "sub_agent")
        .forEach((child) => {
          const subName =
            state.lang === "fa"
              ? child.label_fa || child.label_en
              : child.label_en || child.label_fa;
          const subCls =
            child.status === "COMPLETED"
              ? "done"
              : child.status === "RUNNING" || child.status === "PENDING"
              ? "running"
              : "failed";
          const finding = String(child.output || "")
            .split("\n")
            .find((line) => line.trim());
          items.push(`
            <div class="feed-item sub ${subCls}">
              <span class="dot"></span>
              <div>↳ ${escapeHtml(subName || "")} · ${escapeHtml(statusLabel(child.status))}${
            child.tier ? ` · ${escapeHtml(tierLabel(child.tier))}` : ""
          }${finding ? `<small>${escapeHtml(clampText(finding.replace(/^[-*•]\s*/, ""), 90))}</small>` : ""}</div>
            </div>`);
        });
    });
    (record.limitations || []).forEach((limit) => {
      items.push(`
        <div class="feed-item">
          <span class="dot"></span>
          <div><strong>${escapeHtml(s("limits"))}</strong><small>${escapeHtml(limit)}</small></div>
        </div>`);
    });
    if (record.failures && record.failures.length) {
      record.failures.forEach((failure) => {
        items.push(`
          <div class="feed-item failed"><span class="dot"></span>
          <div><strong>${escapeHtml(state.lang === "fa" ? "خطا" : "Failure")}</strong><small>${escapeHtml(failure)}</small></div></div>`);
      });
    }
    feed.innerHTML = items.join("");
    feed.scrollTop = feed.scrollHeight;
  }

  // The attached document: structure first, then facts, then dates in order.
  function renderDocumentAudit(record) {
    const box = $("#document-box");
    if (!box) return;
    const audit = record.document_audit || {};
    if (!Number(audit.chars)) {
      box.hidden = true;
      box.innerHTML = "";
      return;
    }
    box.hidden = false;
    const missing = Array.isArray(audit.missing) ? audit.missing : [];
    const facts = Array.isArray(audit.facts) ? audit.facts : [];
    const chronology = Array.isArray(audit.chronology) ? audit.chronology : [];
    const kindLabel = { date: s("factDate"), amount: s("factAmount"), duration: s("factDuration"), percent: s("factPercent") };
    box.innerHTML = `
      <div class="doc-head"><svg><use href="#i-scroll"/></svg>${escapeHtml(s("documentTitle"))}
        <span class="doc-count">${fmtNum(Number(audit.clauses || 0))} ${escapeHtml(s("clausesFound"))}</span>
      </div>
      ${
        Number(audit.unnumbered) > 0
          ? `<div class="doc-warn"><svg><use href="#i-scan"/></svg>${fmtNum(
              Number(audit.unnumbered)
            )} ${escapeHtml(s("unnumberedClauses"))}</div>`
          : ""
      }
      ${
        missing.length
          ? `<div class="doc-missing"><span>${escapeHtml(s("missingClauses"))}</span>${missing
              .map(
                (item) =>
                  `<span class="pchip">${escapeHtml(
                    state.lang === "fa" ? item.fa : item.en
                  )}</span>`
              )
              .join("")}</div>`
          : ""
      }
      ${
        facts.length
          ? `<table class="doc-facts"><thead><tr><th>${escapeHtml(s("factKind"))}</th><th>${escapeHtml(
              s("factValue")
            )}</th><th>${escapeHtml(s("factClause"))}</th></tr></thead><tbody>${facts
              .slice(0, 12)
              .map(
                (fact) =>
                  `<tr><td>${escapeHtml(kindLabel[fact.kind] || fact.kind)}</td><td dir="ltr">${escapeHtml(
                    fact.value
                  )}</td><td>${escapeHtml(fact.clause || "—")}</td></tr>`
              )
              .join("")}</tbody></table>`
          : ""
      }
      ${
        chronology.length > 1
          ? `<details class="doc-chrono"><summary>${escapeHtml(s("chronology"))} (${fmtNum(
              chronology.length
            )})</summary><ol>${chronology
              .map(
                (row) =>
                  `<li><b dir="ltr">${escapeHtml(row.date)}</b>${row.clause ? ` · ${escapeHtml(row.clause)}` : ""}</li>`
              )
              .join("")}</ol></details>`
          : ""
      }`;
  }

  function renderScreening(record) {
    const box = $("#screening-box");
    if (!box) return;
    const screening = record.screening || {};
    const hits = Array.isArray(screening.hits) ? screening.hits : [];
    if (!screening.verdict || screening.verdict === "green" || !hits.length) {
      box.hidden = true;
      box.innerHTML = "";
      return;
    }
    box.hidden = false;
    box.className = `screening-box ${screening.verdict}`;
    box.innerHTML = `<div class="screening-head"><svg><use href="#i-scan"/></svg>${escapeHtml(
      s("screeningTitle")
    )}<span class="screening-count">${fmtNum(Number(screening.entries))}</span></div>
      ${hits
        .map(
          (hit) => `<div class="screening-hit ${escapeHtml(hit.verdict)}">
            <strong>${escapeHtml(hit.name)}</strong>
            <span class="verdict ${escapeHtml(hit.verdict)}">${escapeHtml(
            s(hit.verdict === "red" ? "screeningRed" : "screeningYellow")
          )}</span>
            <small>${Math.round(Number(hit.score) * 100)}٪${hit.note ? ` · ${escapeHtml(hit.note)}` : ""}</small>
          </div>`
        )
        .join("")}`;
  }

  function renderSources(record) {
    const box = $("#sources-box");
    const list = $("#sources-list");
    const sources = Array.isArray(record.sources) ? record.sources : [];
    if (!sources.length) {
      box.hidden = true;
      list.innerHTML = "";
      return;
    }
    box.hidden = false;
    const retrieval = record.retrieval || {};
    const head = box.querySelector(".sources-title");
    if (head) {
      head.innerHTML = `<span>${escapeHtml(s("sources"))}</span>${
        Number(retrieval.best) > 0
          ? `<span class="retrieval-note">${escapeHtml(s("retrievalBest"))} ${Math.round(
              Number(retrieval.best) * 100
            )}٪ · ${fmtNum(Number(retrieval.candidates || 0))} → ${fmtNum(
              Number(retrieval.kept || 0)
            )}${retrieval.weak ? ` · ${escapeHtml(s("retrievalWeak"))}` : ""}</span>`
          : ""
      }`;
    }
    list.innerHTML = sources
      .map((source) => {
        const why = Array.isArray(source.why) ? source.why : [];
        const percent = Math.round(Number(source.confidence || 0) * 100);
        return `<li class="source-item">
          <div class="source-top">
            <strong>${escapeHtml(source.title || source.document || "")}</strong>${
              source.section ? ` — ${escapeHtml(source.section)}` : ""
            }
            ${
              percent
                ? `<span class="source-conf" title="${escapeHtml(s("confidence"))}"><i style="width:${percent}%"></i><b>${percent}٪</b></span>`
                : ""
            }
          </div>
          ${why.length ? `<p class="source-why">${escapeHtml(s("whyThisSource"))}: ${why
            .map((reason) => escapeHtml(reason))
            .join(" · ")}</p>` : ""}
        </li>`;
      })
      .join("");
  }

  // ---------------------------------------------------------------- memory
  function agentOf(id) {
    return state.agents.find((agent) => agent.id === id) || null;
  }

  function lessonAgentLabel(item) {
    const known = agentOf(item.agent);
    if (known) return agentLabel(known);
    return state.lang === "fa" ? item.label_fa || item.agent : item.label_en || item.agent;
  }

  function lessonCard(item, options = {}) {
    const accent = item.accent || (agentOf(item.agent) || {}).accent || "#7dd3fc";
    const icon = iconId(item.icon || (agentOf(item.agent) || {}).icon || "memory");
    const scope = item.global
      ? `<span class="tchip small house"><svg><use href="#i-star"/></svg>${escapeHtml(s("houseRule"))}</span>`
      : `<span class="tchip small">${escapeHtml(s("myRule"))}</span>`;
    const proposed = item.status === "proposed";
    const proposedChip = proposed
      ? `<span class="tchip small proposed"><svg><use href="#i-spark"/></svg>${escapeHtml(s("proposedRule"))}</span>`
      : "";
    const uses = Number(item.uses || 0)
      ? `<span class="tchip small muted">${fmtNum(item.uses)} ${escapeHtml(s("usesLabel"))}</span>`
      : "";
    const date = `<span class="tchip small muted">${escapeHtml(fmtTime(item.created_at))}</span>`;
    const scopeButton = options.admin
      ? `<button type="button" class="icon-btn tiny" data-scope="${escapeHtml(item.id)}" title="${escapeHtml(
          item.global ? s("demote") : s("promote")
        )}"><svg><use href="#i-star"/></svg></button>`
      : "";
    const approve = options.admin && proposed
      ? `<button type="button" class="btn btn-ghost btn-sm" data-approve="${escapeHtml(
          item.id
        )}"><svg><use href="#i-check"/></svg>${escapeHtml(s("approveRule"))}</button>`
      : "";
    const canDelete = item.mine || options.admin;
    const del = canDelete
      ? `<button type="button" class="icon-btn tiny danger" data-delete="${escapeHtml(item.id)}" title="${escapeHtml(
          s("delete")
        )}"><svg><use href="#i-trash"/></svg></button>`
      : "";
    return `<article class="lesson-card${item.global ? " is-global" : ""}${
      proposed ? " is-proposed" : ""
    }" style="--accent:${escapeHtml(accent)}">
      <span class="lesson-icon"><svg><use href="#${icon}"/></svg></span>
      <div class="lesson-body">
        <p>${escapeHtml(item.text || "")}</p>
        <div class="lesson-meta">${scope}${proposedChip}${uses}${date}</div>
      </div>
      <div class="lesson-actions">${approve}${scopeButton}${del}</div>
    </article>`;
  }

  // ---------------------------------------------------------------- templates
  function renderTemplateStrip() {
    const strip = $("#template-strip");
    if (!strip) return;
    strip.innerHTML = "";
    if (!state.templateId) return;
    const tpl = state.templates.find((item) => item.id === state.templateId);
    const chip = document.createElement("span");
    chip.className = "attachment-chip template-chip";
    chip.innerHTML = `<span>${escapeHtml(tpl ? tpl.name : state.templateId)} · v${fmtNum(tpl ? tpl.version : 0)}</span>
      <button type="button" aria-label="remove"><svg><use href="#i-x"/></svg></button>`;
    chip.querySelector("button").addEventListener("click", () => {
      state.templateId = null;
      renderTemplateStrip();
    });
    strip.appendChild(chip);
  }

  async function loadTemplates() {
    const list = $("#template-list");
    if (!list) return;
    try {
      const data = await api("/api/templates");
      state.templates = data.templates || [];
    } catch (err) {
      toast(err.localized(), true);
      return;
    }
    renderTemplateList();
    if (state.templateDetail) {
      openTemplate(state.templateDetail.id, true);
    }
  }

  function renderTemplateList() {
    const list = $("#template-list");
    if (!list) return;
    if (!state.templates.length) {
      list.innerHTML = `<div class="empty-state">${escapeHtml(s("noTemplates"))}</div>`;
      return;
    }
    list.innerHTML = state.templates
      .map((item) => {
        const warn = item.unnumbered
          ? `<span class="screening-tag yellow">${fmtNum(item.unnumbered)} ${escapeHtml(s("templateUnnumbered"))}</span>`
          : "";
        return `<button type="button" class="template-card" data-id="${escapeHtml(item.id)}">
          <div class="template-card-head">
            <svg><use href="#i-book"/></svg>
            <b>${escapeHtml(item.name)}</b>
            <span class="template-v">v${fmtNum(item.version)}</span>
            ${warn}
          </div>
          <div class="template-card-meta">
            <span>${fmtNum(item.clauses)} ${escapeHtml(s("clausesFound"))}</span>
            <span>${fmtNum(item.versions)} ${escapeHtml(s("templateVersions"))}</span>
            <span>${fmtNum(item.applied)} ${escapeHtml(s("templateApplied"))}</span>
            ${item.missing ? `<span class="muted">${fmtNum(item.missing)} ${escapeHtml(s("templateMissing"))}</span>` : ""}
          </div>
        </button>`;
      })
      .join("");
    $$(".template-card", list).forEach((card) => {
      card.addEventListener("click", () => openTemplate(card.dataset.id));
    });
  }

  async function openTemplate(id, quiet = false) {
    let detail;
    try {
      detail = await api(`/api/templates/${encodeURIComponent(id)}`);
    } catch (err) {
      if (!quiet) toast(err.localized(), true);
      return;
    }
    state.templateDetail = detail;
    renderTemplateDetail();
  }

  function renderTemplateDetail() {
    const box = $("#template-detail");
    const detail = state.templateDetail;
    if (!box || !detail) return;
    box.hidden = false;
    const versions = detail.versions || [];
    const cards = versions
      .map((version) => {
        const chips = (version.clause_list || [])
          .map((clause) => `<span class="clause-chip">${escapeHtml(clause.number)}<b>${escapeHtml(clause.title)}</b></span>`)
          .join("");
        const unnumbered = version.unnumbered
          ? `<div class="template-warn"><b>${fmtNum(version.unnumbered)} ${escapeHtml(s("templateUnnumbered"))}</b>
              <span>${escapeHtml((version.unnumbered_samples || []).join(" · "))}</span></div>`
          : "";
        const missing = (version.missing || []).length
          ? `<div class="template-missing">${version.missing
              .map((item) => `<span class="screening-tag yellow">${escapeHtml(state.lang === "fa" ? item.fa : item.en)}</span>`)
              .join("")}</div>`
          : "";
        const compare = version.number > 1
          ? `<button type="button" class="btn btn-ghost" data-compare="${version.number}">
               <span>${escapeHtml(s("compareWithPrevious"))}</span></button>`
          : "";
        return `<article class="template-version" data-number="${version.number}">
          <header>
            <b>v${fmtNum(version.number)}</b>
            ${version.note ? `<span class="muted">${escapeHtml(version.note)}</span>` : ""}
            <span class="muted">${fmtNum(version.clauses)} ${escapeHtml(s("clausesFound"))}</span>
            ${compare}
          </header>
          ${unnumbered}
          ${missing}
          <div class="clause-chips">${chips}</div>
          <div class="template-diff" data-diff="${version.number}" hidden></div>
        </article>`;
      })
      .join("");
    box.innerHTML = `<div class="template-detail-head">
        <div>
          <h3>${escapeHtml(detail.name)}</h3>
          <p class="muted">${fmtNum(versions.length)} ${escapeHtml(s("templateVersions"))} · ${fmtNum(detail.applied)} ${escapeHtml(s("templateApplied"))}</p>
        </div>
        <div class="template-actions">
          <button type="button" class="btn btn-primary" data-action="use">${escapeHtml(s("useTemplate"))}</button>
          <button type="button" class="btn" data-action="version">${escapeHtml(s("newVersion"))}</button>
          <button type="button" class="btn btn-ghost" data-action="delete">${escapeHtml(s("deleteTemplate"))}</button>
        </div>
      </div>
      ${cards}`;
    box.querySelector('[data-action="use"]').addEventListener("click", () => {
      state.templateId = detail.id;
      renderTemplateStrip();
      toast(s("inUse"));
      switchTab("chat");
      if (input) input.focus();
    });
    box.querySelector('[data-action="version"]').addEventListener("click", () => openVersionModal(detail));
    box.querySelector('[data-action="delete"]').addEventListener("click", async () => {
      try {
        await api(`/api/templates/${encodeURIComponent(detail.id)}`, { method: "DELETE" });
        toast(s("templateDeleted"));
        state.templateDetail = null;
        state.templateId = state.templateId === detail.id ? null : state.templateId;
        renderTemplateStrip();
        box.hidden = true;
        box.innerHTML = "";
        await loadTemplates();
      } catch (err) {
        toast(err.localized(), true);
      }
    });
    $$("[data-compare]", box).forEach((button) => {
      button.addEventListener("click", () => {
        const to = Number(button.dataset.compare);
        compareVersions(detail.id, to - 1, to);
      });
    });
  }

  async function compareVersions(id, a, b) {
    const target = $(`[data-diff="${b}"]`);
    if (!target) return;
    try {
      const diff = await api(`/api/templates/${encodeURIComponent(id)}/diff?a=${a}&b=${b}`);
      const group = (label, items, render) =>
        items.length
          ? `<div class="diff-group"><b>${escapeHtml(label)}</b><div>${items.map(render).join("")}</div></div>`
          : "";
      const body = [
        group(s("diffAdded"), diff.added || [], (item) => `<span class="diff-pill add">${escapeHtml(item.number)} ${escapeHtml(item.title)}</span>`),
        group(s("diffRemoved"), diff.removed || [], (item) => `<span class="diff-pill remove">${escapeHtml(item.number)} ${escapeHtml(item.title)}</span>`),
        group(s("diffChanged"), diff.changed || [], (item) => `<details class="diff-change">
            <summary>${escapeHtml(item.number)} <span class="muted">${fmtNum(item.similarity)}% ${escapeHtml(s("similarity"))}</span></summary>
            <div class="diff-before">${escapeHtml(item.before)}</div>
            <div class="diff-after">${escapeHtml(item.after)}</div>
          </details>`),
      ].join("");
      target.innerHTML = body || `<div class="empty-state">${escapeHtml(s("diffNone"))}</div>`;
      target.hidden = false;
    } catch (err) {
      toast(err.localized(), true);
    }
  }

  function openCreateModal(showUnnumbered) {
    const samples = (showUnnumbered && showUnnumbered.samples) || [];
    openModal({
      title: s("newTemplate"),
      body: `<label class="field"><span>${escapeHtml(s("templateName"))}</span>
          <input id="tpl-name" type="text" maxlength="120" ${samples.length ? `value="${escapeHtml(showUnnumbered.name)}"` : ""} />
        </label>
        <label class="field"><span>${escapeHtml(s("templateText"))}</span>
          <textarea id="tpl-text" rows="12" spellcheck="false">${samples.length ? escapeHtml(showUnnumbered.text) : ""}</textarea>
        </label>
        <label class="field"><span>${escapeHtml(s("versionNote"))}</span>
          <input id="tpl-note" type="text" maxlength="200" />
        </label>
        ${samples.length
          ? `<div class="template-warn"><b>${escapeHtml(showUnnumbered.message)}</b>
               <span>${escapeHtml(samples.join(" · "))}</span></div>`
          : ""}`,
      footer: samples.length
        ? [{ label: s("saveAnyway"), className: "btn-primary", onClick: () => submitCreate(true, showUnnumbered) }]
        : [{ label: s("saveTemplate"), className: "btn-primary", onClick: () => submitCreate(false) }],
    });
  }

  async function submitCreate(force, previous) {
    const name = ($("#tpl-name") && $("#tpl-name").value.trim()) || (previous && previous.name) || "";
    const text = ($("#tpl-text") && $("#tpl-text").value) || (previous && previous.text) || "";
    const note = ($("#tpl-note") && $("#tpl-note").value.trim()) || "";
    if (!name || !text.trim()) {
      toast(state.lang === "fa" ? "نام و متن لازم است." : "A name and text are required.", true);
      return;
    }
    try {
      const created = await api("/api/templates", { method: "POST", body: { name, text, note, force: Boolean(force) } });
      closeModal();
      toast(s("templateSaved"));
      state.templateDetail = created;
      await loadTemplates();
    } catch (err) {
      if (err.code === "unnumbered_clauses" && !force) {
        const data = err.data || {};
        openCreateModal({ name, text, message: err.localized(), samples: data.samples || [] });
        return;
      }
      toast(err.localized(), true);
    }
  }

  function openVersionModal(detail) {
    const current = (detail.versions || [])[(detail.versions || []).length - 1];
    openModal({
      title: s("newVersion"),
      body: `<label class="field"><span>${escapeHtml(s("templateText"))}</span>
          <textarea id="tpl-version-text" rows="14" spellcheck="false">${escapeHtml(current ? current.text : "")}</textarea>
        </label>
        <label class="field"><span>${escapeHtml(s("versionNote"))}</span>
          <input id="tpl-version-note" type="text" maxlength="200" />
        </label>`,
      footer: [{ label: s("saveTemplate"), className: "btn-primary", onClick: () => submitVersion(detail.id, false) }],
    });
  }

  async function submitVersion(id, force) {
    const text = ($("#tpl-version-text") && $("#tpl-version-text").value) || "";
    const note = ($("#tpl-version-note") && $("#tpl-version-note").value.trim()) || "";
    if (!text.trim()) return;
    try {
      const updated = await api(`/api/templates/${encodeURIComponent(id)}/versions`, {
        method: "POST",
        body: { text, note, force: Boolean(force) },
      });
      closeModal();
      toast(s("versionSaved"));
      state.templateDetail = updated;
      await loadTemplates();
    } catch (err) {
      if (err.code === "unnumbered_clauses" && !force) {
        openModal({
          title: s("newVersion"),
          body: `<p>${escapeHtml(err.localized())}</p>`,
          footer: [{ label: s("saveAnyway"), className: "btn-primary", onClick: () => submitVersion(id, true) }],
        });
        return;
      }
      toast(err.localized(), true);
    }
  }

  function bindTemplateControls() {
    const button = $("#template-new");
    if (button) button.addEventListener("click", () => openCreateModal(null));
  }

  async function loadMemory() {
    const list = $("#memory-list");
    if (!list) return;
    try {
      const data = await api("/api/memory");
      state.memory = data.items || [];
    } catch (err) {
      toast(err.localized(), true);
      return;
    }
    renderMemoryView();
  }

  function renderMemoryView() {
    const list = $("#memory-list");
    if (!list) return;
    const items = state.memory || [];
    const head = `<div class="memory-head">
      <span class="lesson-icon big"><svg><use href="#i-memory"/></svg></span>
      <div><h3>${escapeHtml(s("learnedRules"))} <b>${fmtNum(items.length)}</b></h3>
      <p>${escapeHtml(s("memoryHint"))}</p></div>
    </div>`;
    if (!items.length) {
      list.innerHTML = `${head}<div class="empty-state">${escapeHtml(s("memoryEmpty"))}</div>`;
      return;
    }
    const groups = new Map();
    items.forEach((item) => {
      if (!groups.has(item.agent)) groups.set(item.agent, []);
      groups.get(item.agent).push(item);
    });
    const html = [];
    html.push(head);
    groups.forEach((entries, agentId) => {
      const sample = entries[0];
      const accent = sample.accent || "#7dd3fc";
      html.push(`<section class="memory-group" style="--accent:${escapeHtml(accent)}">
        <header class="memory-group-head">
          <span class="memory-group-icon"><svg><use href="#${iconId(sample.icon || "spark")}"/></svg></span>
          <strong>${escapeHtml(lessonAgentLabel(sample))}</strong>
          <span class="tchip small muted">${fmtNum(entries.length)}</span>
        </header>
        ${entries.map((item) => lessonCard(item)).join("")}
      </section>`);
    });
    list.innerHTML = html.join("");
  }

  $("#memory-list").addEventListener("click", async (event) => {
    const del = event.target.closest("[data-delete]");
    if (!del) return;
    if (!window.confirm(s("confirmDelete"))) return;
    try {
      await api(`/api/memory/${del.dataset.delete}`, { method: "DELETE" });
      state.memory = (state.memory || []).filter((item) => item.id !== del.dataset.delete);
      renderMemoryView();
      toast(s("finished"));
    } catch (err) {
      toast(err.localized(), true);
    }
  });

  // ---------------------------------------------------------------- feedback
  function openFeedback(record, agentId, subAgentId) {
    if (!record) return;
    const run = record;
    const router = run.router || {};
    const fallbackAgent =
      agentId ||
      router.primary_agent ||
      (((run.workflow || {}).children || []).find((node) => node.kind === "agent") || {}).agent ||
      "";
    const choices = state.agents.slice();
    const selectHtml = choices.length
      ? `<label class="field"><span>${escapeHtml(s("agentNode"))}</span>
           <select id="fb-agent">
             ${choices
               .map(
                 (agent) =>
                   `<option value="${escapeHtml(agent.id)}"${
                     agent.id === fallbackAgent ? " selected" : ""
                   }>${escapeHtml(agentLabel(agent))}</option>`
               )
               .join("")}
           </select></label>
        <label class="field"><span>${escapeHtml(s("privacySubScope"))}</span>
           <select id="fb-sub"></select></label>`
      : "";
    openModal({
      title: s("teachTitle"),
      body: `<form id="fb-form" class="form-grid">
        <p class="muted-block">${escapeHtml(s("teachNote"))}</p>
        ${selectHtml}
        <label class="field"><span>${escapeHtml(s("correctAnswer"))}</span>
          <textarea id="fb-correction" rows="3" maxlength="2000" placeholder="${escapeHtml(
            s("correctionPlaceholder")
          )}" required></textarea></label>
        <label class="field"><span>${escapeHtml(s("correctedAnswer"))}</span>
          <textarea id="fb-answer" rows="3" maxlength="4000" placeholder="${escapeHtml(
            s("correctedPlaceholder")
          )}"></textarea></label>
        <div class="form-error" id="fb-error" hidden></div>
      </form>`,
      footer: [
        { label: s("cancel"), className: "btn-ghost", onClick: closeModal },
        {
          label: s("save"),
          className: "btn-primary",
          onClick: async (button) => {
            const form = $("#fb-form");
            const correction = $("#fb-correction").value.trim();
            const answer = $("#fb-answer").value.trim();
            const errorBox = $("#fb-error");
            if (correction.length < 8) {
              errorBox.textContent =
                state.lang === "fa" ? "اصلاح را کامل‌تر بنویسید." : "Describe the correction in a full sentence.";
              errorBox.hidden = false;
              return;
            }
            const agentEl = $("#fb-agent");
            const subEl = $("#fb-sub");
            const body = { correction };
            if (answer) body.corrected_answer = answer;
            if (agentEl && agentEl.value) body.agent = agentEl.value;
            if (subEl && subEl.value) body.sub_agent = subEl.value;
            button.disabled = true;
            button.textContent = s("teaching");
            try {
              await api(`/api/executions/${run.execution_id}/feedback`, { method: "POST", body });
              closeModal();
              toast(s("taught"));
              if (state.view === "memory") loadMemory();
            } catch (err) {
              errorBox.textContent = err.localized();
              errorBox.hidden = false;
              button.disabled = false;
              button.textContent = s("save");
            }
          },
        },
      ],
    });
    // The sub-agent list follows the chosen specialist: a rule can be scoped to
    // one part of its team, or to the specialist as a whole.
    const fillSubs = () => {
      const agentEl = $("#fb-agent");
      const subEl = $("#fb-sub");
      if (!agentEl || !subEl) return;
      const agent = agentById(agentEl.value) || {};
      const subs = Array.isArray(agent.sub_agents) ? agent.sub_agents : [];
      subEl.innerHTML = [`<option value="">${escapeHtml(s("privacyWholeAgent"))}</option>`]
        .concat(
          subs.map(
            (sub) =>
              `<option value="${escapeHtml(sub.id)}"${
                subAgentId && sub.id === subAgentId ? " selected" : ""
              }>${escapeHtml(state.lang === "fa" ? sub.label_fa : sub.label_en)}</option>`
          )
        )
        .join("");
    };
    fillSubs();
    const agentSelect = $("#fb-agent");
    if (agentSelect) {
      agentSelect.addEventListener("change", () => {
        subAgentId = "";
        fillSubs();
      });
    }
    setTimeout(() => {
      const input = $("#fb-correction");
      if (input) input.focus();
    }, 60);
  }

  /// PDF needs LibreOffice on the server; the run records whether it was there.
  function pdfReady(record) {
    const publisher = (record && record.publisher) || {};
    return Array.isArray(publisher.formats) && publisher.formats.includes("pdf");
  }

  /// The human gate: while a run waits on gate 1 (deal-breaker) or 2 (sign-off),
  /// the desk says so at the top and takes the decision in one click.
  function renderHitl(record) {
    const banner = $("#hitl-banner");
    if (!banner) return;
    const gates = Array.isArray(record && record.gates) ? record.gates : [];
    const pending = gates.filter((gate) => gate.status === "pending");
    if (!pending.length || !record || !record.execution_id) {
      banner.hidden = true;
      return;
    }
    const gate = pending[0];
    const fa = state.lang === "fa";
    $("#hitl-title").textContent = fa
      ? `دروازهٔ ${fmtNum(Number(gate.gate || 1))} · ${gate.kind === "deal_breaker" ? "معامله‌شکن" : "امضای وکیل"}`
      : `Gate ${fmtNum(Number(gate.gate || 1))} · ${gate.kind === "deal_breaker" ? "deal-breaker" : "sign-off"}`;
    $("#hitl-question").textContent = fa ? gate.question_fa || "" : gate.question_en || "";
    const approve = $("#hitl-approve");
    const reject = $("#hitl-reject");
    approve.textContent = fa ? "تأیید و ادامه" : "Approve and continue";
    reject.textContent = fa ? "رد" : "Reject";
    const answer = async (decision) => {
      approve.disabled = true;
      reject.disabled = true;
      try {
        const updated = await api(`/api/executions/${record.execution_id}/gate`, {
          method: "POST",
          body: { gate: Number(gate.gate || 1), decision, note: "" },
        });
        renderRecord(updated, { silent: true });
        toast(decision === "approve" ? s("gateApproved") : s("gateRejected"));
      } catch (err) {
        toast(err.localized(), true);
      } finally {
        approve.disabled = false;
        reject.disabled = false;
      }
    };
    approve.onclick = () => answer("approve");
    reject.onclick = () => answer("reject");
    banner.hidden = false;
  }

  function attachAnswerActions(placeholder, record) {
    if (!record || !record.execution_id) return;
    if (!["COMPLETED", "PARTIAL"].includes(record.status)) return;
    const body = placeholder.querySelector(".msg-body");
    if (!body || body.querySelector(".msg-actions")) return;
    const actions = document.createElement("div");
    actions.className = "msg-actions";
    actions.innerHTML = `
      <button type="button" class="btn btn-ghost btn-sm" data-act="teach"><svg><use href="#i-teach"/></svg>${escapeHtml(
        s("correctAnswer")
      )}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-act="tree"><svg><use href="#i-route"/></svg>${escapeHtml(
        s("openTree")
      )}</button>
      <a class="btn btn-ghost btn-sm" href="/api/executions/${encodeURIComponent(
        record.execution_id
      )}/export.docx" download data-act="docx"><svg><use href="#i-scroll"/></svg>${escapeHtml(
        s("exportWord")
      )}</a>
      <a class="btn btn-ghost btn-sm${pdfReady(record) ? "" : " is-off"}" href="/api/executions/${encodeURIComponent(
        record.execution_id
      )}/export.pdf" ${pdfReady(record) ? "download" : 'aria-disabled="true" title="' + escapeHtml(s("pdfNeedsConverter")) + '"'} data-act="pdf"><svg><use href="#i-extract"/></svg>${escapeHtml(
        s("exportPdf")
      )}</a>`;
    actions.querySelector('[data-act="teach"]').addEventListener("click", () => openFeedback(record));
    actions.querySelector('[data-act="tree"]').addEventListener("click", () => {
      const workflow = record.workflow || {};
      openNode(workflow.id || "root");
      const stage = $("#stage");
      if (stage) stage.scrollIntoView({ behavior: "smooth", block: "nearest" });
    });
    body.appendChild(actions);
  }

  // ---------------------------------------------------------------- admin memory
  async function loadMemoryTab() {
    const panel = $("#admin-memory");
    if (!panel) return;
    const catalog = state.adminCatalog.length ? state.adminCatalog : state.agents;
    let items = [];
    try {
      const data = await api("/api/admin/memory");
      items = data.items || [];
    } catch (err) {
      toast(err.localized(), true);
      return;
    }
    const select = catalog.length
      ? `<select id="am-agent">${catalog
          .map(
            (agent) =>
              `<option value="${escapeHtml(agent.id)}">${escapeHtml(
                state.lang === "fa" ? agent.label_fa : agent.label_en
              )}</option>`
          )
          .join("")}</select>`
      : `<input id="am-agent" placeholder="agent id" />`;
    const proposedCount = items.filter((item) => item.status === "proposed").length;
    panel.innerHTML = `
      <div class="panel">
        <div class="panel-head"><div><h3>${escapeHtml(s("houseRule"))}</h3><p>${escapeHtml(s("memoryNote"))}</p></div>${
          proposedCount
            ? `<span class="tchip proposed"><svg><use href="#i-spark"/></svg>${fmtNum(proposedCount)} ${escapeHtml(
                s("proposedCount")
              )}</span>`
            : ""
        }</div>
        <div class="memory-compose">
          ${select}
          <textarea id="am-text" rows="2" maxlength="2000" placeholder="${escapeHtml(s("ruleText"))}"></textarea>
          <button type="button" class="btn btn-primary" id="am-add"><svg><use href="#i-plus"/></svg>${escapeHtml(s("addRule"))}</button>
        </div>
      </div>
      <div class="memory-list" id="admin-memory-list">
        ${items.length ? items.map((item) => lessonCard(item, { admin: true })).join("") : `<div class="empty-state">${escapeHtml(s("memoryEmpty"))}</div>`}
      </div>`;
    const refresh = () => loadMemoryTab();
    $("#am-add").addEventListener("click", async () => {
      const text = $("#am-text").value.trim();
      if (!text) {
        toast(s("textRequired"), true);
        return;
      }
      const agentEl = $("#am-agent");
      try {
        await api("/api/admin/memory", {
          method: "POST",
          body: { agent: agentEl.value, text, scope: "global" },
        });
        toast(s("taught"));
        refresh();
      } catch (err) {
        toast(err.localized(), true);
      }
    });
    $("#admin-memory-list").addEventListener("click", async (event) => {
      const del = event.target.closest("[data-delete]");
      const scope = event.target.closest("[data-scope]");
      const approve = event.target.closest("[data-approve]");
      if (approve) {
        try {
          await api(`/api/admin/memory/${approve.dataset.approve}`, {
            method: "PATCH",
            body: { status: "active" },
          });
          toast(s("ruleApproved"));
          refresh();
        } catch (err) {
          toast(err.localized(), true);
        }
        return;
      }
      if (del) {
        if (!window.confirm(s("confirmDelete"))) return;
        try {
          await api(`/api/admin/memory/${del.dataset.delete}`, { method: "DELETE" });
          refresh();
        } catch (err) {
          toast(err.localized(), true);
        }
        return;
      }
      if (scope) {
        const item = items.find((entry) => entry.id === scope.dataset.scope);
        if (!item) return;
        try {
          await api(`/api/admin/memory/${scope.dataset.scope}`, {
            method: "PATCH",
            body: { scope: item.global ? "user" : "global" },
          });
          refresh();
        } catch (err) {
          toast(err.localized(), true);
        }
      }
    });
  }

  // ---------------------------------------------------------------- history
  async function loadHistory(silent = false) {
    try {
      const data = await api("/api/executions?limit=40");
      state.historyLoaded = true;
      const list = $("#history-list");
      const items = data.items || [];
      if (!items.length) {
        list.innerHTML = `<div class="empty-state">${escapeHtml(s("historyEmpty"))}</div>`;
        return;
      }
      list.innerHTML = items
        .map(
          (item) => `
        <button class="history-item" data-id="${escapeHtml(item.execution_id)}">
          <h3>${escapeHtml(item.request || "")}</h3>
          <p>${escapeHtml(item.preview || "")}</p>
          <div class="history-meta">
            <span class="tag">${escapeHtml(statusLabel(item.status))}</span>
            ${item.primary_agent ? `<span class="tag">${escapeHtml(agentLabel(agentById(item.primary_agent)) || item.primary_agent)}</span>` : ""}
            ${
              Number(item.privacy_total) > 0
                ? `<span class="tag privacy-tag"><svg class="tag-icon"><use href="#i-shield"/></svg>${fmtNum(
                    Number(item.privacy_total)
                  )}</span>`
                : ""
            }
            ${
              Number(item.citations_removed) > 0
                ? `<span class="tag warn" title="${escapeHtml(s("citationsRemoved"))}">${escapeHtml(
                    s("citationsRemoved")
                  )}: ${fmtNum(Number(item.citations_removed))}</span>`
                : ""
            }
            <span>${escapeHtml(fmtTime(item.created_at))}</span>
          </div>
        </button>`
        )
        .join("");
      $$(".history-item", list).forEach((button) => {
        button.addEventListener("click", () => openExecution(button.dataset.id));
      });
    } catch (err) {
      if (!silent) toast(err.localized(), true);
    }
  }

  async function openExecution(id) {
    try {
      const record = await api(`/api/executions/${id}`);
      $("#messages").innerHTML = "";
      addMessage({ role: "user", html: `<div class="md">${md(record.request || "")}</div>` });
      const placeholder = addMessage({ role: "assistant", html: "" });
      state.lastRecord = record;
      renderRecord(record, { placeholder });
      switchTab("chat");
      const bubble = placeholder.querySelector(".msg-bubble");
      if (record.status === "REFUSED") bubble.classList.add("refused");
      if (record.status === "FAILED" || record.status === "UNAUTHORIZED") bubble.classList.add("failed");
    } catch (err) {
      toast(err.localized(), true);
    }
  }

  // ---------------------------------------------------------------- admin
  async function loadAdmin(tab) {
    if (!state.me || !state.me.is_admin) return;
    try {
      if (tab === "overview") return await loadOverview();
      if (tab === "users") return await loadUsers();
      if (tab === "usage") return await loadUsageTab();
      if (tab === "memory") return await loadMemoryTab();
      if (tab === "audit") return await loadAuditTab();
    } catch (err) {
      toast(err.localized(), true);
    }
  }

  async function loadOverview() {
    const [data, users] = await Promise.all([api("/api/admin/overview"), api("/api/admin/users")]);
    state.adminUsers = users.items || [];
    state.adminCatalog = users.agents || [];
    const panel = $("#admin-overview");
    const stats = [
      [s("users"), fmtNum(data.users_active), `${fmtNum(data.users_total)} total`],
      [state.lang === "fa" ? "نشست‌های فعال" : "Active sessions", fmtNum(data.sessions_active), ""],
      [state.lang === "fa" ? "اجراهای امروز" : "Executions today", fmtNum(data.executions_today), `${fmtNum(data.live_executions)} live`],
      [state.lang === "fa" ? "توکن این ماه" : "Tokens this month", fmtNum(data.tokens_this_month), fmtNum(data.requests_this_month) + " req"],
      [state.lang === "fa" ? "کتابخانهٔ دانش" : "Knowledge base", fmtNum(data.knowledge_documents), state.lang === "fa" ? "سند" : "documents"],
      [state.lang === "fa" ? "مدل" : "Model", data.model_configured ? "✓" : "—", data.model || ""],
    ];
    panel.innerHTML = `
      <div class="stat-grid">
        ${stats
          .map(
            ([label, value, sub]) => `<div class="stat"><span>${escapeHtml(label)}</span><strong>${escapeHtml(value)}</strong><small>${escapeHtml(sub)}</small></div>`
          )
          .join("")}
      </div>
      <div class="panel">
        <div class="panel-head"><div><h3>${escapeHtml(state.lang === "fa" ? "وضعیت سامانه" : "System state")}</h3>
        <p>${escapeHtml(state.lang === "fa" ? "ماه جاری" : "Current month")}: ${escapeHtml(data.month || "")} · uptime ${fmtNum(data.uptime_secs)}s</p></div></div>
        ${
          data.bootstrap_password_in_use
            ? `<div class="form-error">${escapeHtml(
                state.lang === "fa"
                  ? "گذرواژهٔ مدیر هنوز همان مقدار محیط است؛ آن را تغییر دهید."
                  : "The administrator password is still the bootstrap value; change it."
              )}</div>`
            : ""
        }
        <p class="muted-block">${escapeHtml(
          state.lang === "fa"
            ? "هر اجرا در فایل‌های JSON روی دیسک ذخیره می‌شود و هر اقدام مدیریتی در گزارش ممیزی ثبت می‌گردد."
            : "Every execution is persisted as a JSON record and every administrative action is written to the audit log."
        )}</p>
      </div>
      ${adminFreeBlock(data.free)}
      ${adminPrivacyBlock(data.privacy)}`;
  }

  /// The free ladder: which providers answer first and how much of today's
  /// allowance is left. Keys are never part of this response.
  function adminFreeBlock(free) {
    if (!free) return "";
    const providers = Array.isArray(free.providers) ? free.providers : [];
    const budget = free.budget || {};
    const allowance = budget.unlimited
      ? state.lang === "fa" ? "بی‌سقف" : "unlimited"
      : `${fmtNum(budget.used)} / ${fmtNum(budget.limit)}`;
    const rows = providers.length
      ? providers
          .map(
            (item, index) => `<div class="free-row">
              <span class="free-rank">${fmtNum(index + 1)}</span>
              <b>${escapeHtml(item.name || item.provider)}</b>
              <code>${escapeHtml(item.model)}</code>
              <small>${escapeHtml(item.rate_limit || "")}</small>
              ${item.anonymous ? `<span class="pchip">${state.lang === "fa" ? "بی‌کلید" : "no key"}</span>` : ""}
            </div>`
          )
          .join("")
      : `<p class="muted-block">${escapeHtml(s("freeNone"))}</p>`;
    return `<div class="panel free-panel">
        <div class="panel-head"><div><h3>${escapeHtml(s("freeLadder"))}</h3>
        <p>${escapeHtml(s("freePolicy"))}: ${escapeHtml(free.policy || "prefer")} · ${escapeHtml(
          s("freeBudget")
        )}: ${escapeHtml(allowance)}${
          budget.exhausted ? ` — ${escapeHtml(state.lang === "fa" ? "به سراغ نسخهٔ پولی می‌رود" : "paid tier takes over")}` : ""
        }</p></div></div>
        <div class="free-list">${rows}</div>
        <p class="muted-block"><a href="${escapeHtml(free.source || "")}" target="_blank" rel="noopener">${escapeHtml(
          s("freeSource")
        )}</a></p>
      </div>`;
  }

  /// The privacy policy in force, read straight from the server's configuration.
  function adminPrivacyBlock(privacy) {
    if (!privacy) return "";
    const levels = privacy.levels || {};
    const overrides = Array.isArray(privacy.overrides) ? privacy.overrides : [];
    const levelCells = [
      ["router", levels.router],
      ["sub_agents", levels.sub_agents],
      ["agents", levels.agents],
      ["synthesis", levels.synthesis],
    ]
      .map(
        ([key, level]) =>
          `<div><dt>${escapeHtml(key)}</dt><dd>${escapeHtml(levelLabel(level))}</dd></div>`
      )
      .join("");
    const overrideRows = overrides
      .map(
        (item) =>
          `<span class="pchip">${escapeHtml(agentLabel(agentById(item.agent)) || item.agent)}<b>${escapeHtml(
            levelLabel(item.level)
          )}</b></span>`
      )
      .join("");
    return `<div class="panel">
        <div class="panel-head"><div><h3>${escapeHtml(s("privacy"))}</h3>
        <p>${escapeHtml(s("privacyHint"))}</p></div>
        <span class="privacy-level">${escapeHtml(s("privacyMode"))}: ${escapeHtml(
      levelLabel(privacy.mode)
    )}</span></div>
        <dl class="np-meta"><div><dt>${escapeHtml(s("privacyMode"))}</dt><dd>${escapeHtml(
      levelLabel(privacy.mode)
    )}</dd></div>${levelCells}</dl>
        ${overrideRows ? `<div class="pchips">${overrideRows}</div>` : ""}
        <p class="muted-block">${escapeHtml(
          state.lang === "fa"
            ? "این مقدار از متغیرهای محیطی خوانده می‌شود: LB_PRIVACY برای همه و LB_PRIVACY_<AGENT> برای یک ایجنت."
            : "This value comes from the environment: LB_PRIVACY for all agents and LB_PRIVACY_<AGENT> for one."
        )}</p>
      </div>`;
  }

  function agentOptions(selected) {
    const catalogAgents = state.adminCatalog.length ? state.adminCatalog : state.agents;
    return catalogAgents
      .map((agent) => {
        const label = state.lang === "fa" ? agent.label_fa : agent.label_en;
        return `<label class="check-row"><span class="sw"><svg><use href="#${iconId(agent.icon)}"/></svg>${escapeHtml(label)}</span>
          <span class="switch"><input type="checkbox" data-agent-toggle="${escapeHtml(agent.id)}" ${
            selected.includes(agent.id) ? "checked" : ""
          } /><span></span></span></label>`;
      })
      .join("");
  }

  function readSelectedAgents() {
    return $$("[data-agent-toggle]")
      .filter((input) => input.checked)
      .map((input) => input.dataset.agentToggle);
  }

  async function loadUsers() {
    const data = await api("/api/admin/users");
    state.adminUsers = data.items || [];
    state.adminCatalog = data.agents || [];
    const panel = $("#admin-users");
    const rows = state.adminUsers
      .map((user) => {
        const usage = user.usage || {};
        const quota = user.quota || {};
        const tokens = Number(usage.total_tokens || 0);
        const quotaTokens = Number(quota.monthly_tokens || 0);
        const over = quotaTokens > 0 && tokens >= quotaTokens;
        const agentsPills = (user.agents || []).length
          ? (user.agents || [])
              .map((id) => `<span class="pill on">${escapeHtml(agentLabel(agentById(id)) || id)}</span>`)
              .join("")
          : `<span class="pill">—</span>`;
        return `<tr data-user="${escapeHtml(user.id)}">
          <td><div class="cell-user"><div class="user-avatar">${escapeHtml((user.display_name || user.username || "?").slice(0, 1))}</div>
            <div><div>${escapeHtml(user.display_name || user.username)}</div><small>@${escapeHtml(user.username)}</small></div></div></td>
          <td>${escapeHtml(user.is_admin ? s("admin") : s("member"))}</td>
          <td><div class="agent-pills">${agentsPills}</div></td>
          <td>${fmtNum(tokens)}${quotaTokens ? ` / ${fmtNum(quotaTokens)}` : ""} ${over ? `<span class="tag bad">${escapeHtml(s("overQuota"))}</span>` : ""}</td>
          <td>${user.must_change_password ? `<span class="tag warn">${escapeHtml(state.lang === "fa" ? "تغییر گذرواژه" : "must change")}</span>` : `<span class="tag ok">✓</span>`}</td>
          <td>${user.active ? `<span class="tag ok">${escapeHtml(s("enabled"))}</span>` : `<span class="tag bad">${escapeHtml(s("disabled"))}</span>`}</td>
          <td><div class="row-actions">
            <button class="btn btn-sm" data-action="edit">${escapeHtml(s("edit"))}</button>
            <button class="btn btn-sm" data-action="reset">${escapeHtml(s("resetPassword"))}</button>
            <button class="btn btn-sm" data-action="revoke">${escapeHtml(s("revoke"))}</button>
            <button class="btn btn-sm ${user.active ? "btn-danger" : ""}" data-action="toggle">${escapeHtml(user.active ? s("deactivate") : s("activate"))}</button>
          </div></td>
        </tr>`;
      })
      .join("");
    panel.innerHTML = `
      <div class="panel">
        <div class="panel-head">
          <div><h3>${escapeHtml(s("users"))}</h3><p>${escapeHtml(
            state.lang === "fa"
              ? "ساخت حساب، تعیین ایجنت‌های مجاز، سقف مصرف و بازنشانی گذرواژه"
              : "Create accounts, grant agents, set ceilings and reset passwords"
          )}</p></div>
          <button class="btn btn-primary" id="btn-create-user">${escapeHtml(s("createUser"))}</button>
        </div>
        <div class="table-wrap">
          <table class="data">
            <thead><tr>
              <th>${escapeHtml(s("username"))}</th><th>${escapeHtml(s("role"))}</th>
              <th>${escapeHtml(s("agentAccess"))}</th><th>${escapeHtml(s("tokens"))}</th>
              <th>${escapeHtml(state.lang === "fa" ? "وضعیت گذرواژه" : "Password")}</th>
              <th>${escapeHtml(state.lang === "fa" ? "وضعیت" : "State")}</th>
              <th>${escapeHtml(s("actions"))}</th>
            </tr></thead>
            <tbody>${rows || `<tr><td colspan="7"><div class="empty-state">${escapeHtml(
              state.lang === "fa" ? "کاربری وجود ندارد." : "No users yet."
            )}</div></td></tr>`}</tbody>
          </table>
        </div>
      </div>`;
    $("#btn-create-user").addEventListener("click", openCreateUser);
    $$("#admin-users [data-action]").forEach((button) => {
      button.addEventListener("click", () => {
        const tr = button.closest("tr");
        handleUserAction(button.dataset.action, tr.dataset.user);
      });
    });
  }

  function findUser(id) {
    return state.adminUsers.find((user) => user.id === id);
  }

  async function handleUserAction(action, userId) {
    const user = findUser(userId);
    if (!user) return;
    if (action === "edit") return openEditUser(user);
    if (action === "reset") return openResetPassword(user);
    if (action === "revoke") {
      try {
        await api(`/api/admin/users/${userId}/revoke-sessions`, { method: "POST" });
        toast(state.lang === "fa" ? "همهٔ نشست‌های کاربر بسته شد." : "All sessions for that user were ended.");
      } catch (err) {
        toast(err.localized(), true);
      }
      return;
    }
    if (action === "toggle") {
      try {
        await api(`/api/admin/users/${userId}`, { method: "PATCH", body: { active: !user.active } });
        await loadUsers();
      } catch (err) {
        toast(err.localized(), true);
      }
    }
  }

  function openCreateUser() {
    const body = `
      <div id="cu-error" class="form-error" hidden></div>
      <label class="field"><span>${escapeHtml(s("username"))}</span><input id="cu-username" spellcheck="false" /></label>
      <label class="field"><span>${escapeHtml(s("displayName"))}</span><input id="cu-name" /></label>
      <label class="field"><span>${escapeHtml(s("role"))}</span>
        <select id="cu-role"><option value="member">${escapeHtml(s("member"))}</option><option value="admin">${escapeHtml(s("admin"))}</option></select></label>
      <div class="field"><span>${escapeHtml(s("agentAccess"))}</span><div class="checklist">${agentOptions([])}</div></div>
      <label class="field"><span>${escapeHtml(s("quotaTokens"))}</span><input id="cu-quota-tokens" type="number" min="0" step="1000" value="200000" /></label>
      <label class="field"><span>${escapeHtml(s("quotaRequests"))}</span><input id="cu-quota-requests" type="number" min="0" step="10" value="200" /></label>
      <label class="field"><span>${escapeHtml(s("initialPassword"))}</span><input id="cu-password" type="text" spellcheck="false" /></label>`;
    openModal({
      title: s("createUser"),
      body,
      footer: [
        { label: s("cancel"), className: "btn-ghost", onClick: closeModal },
        {
          label: s("createUser"),
          className: "btn-primary",
          onClick: async (btn) => {
            const errorBox = $("#cu-error");
            errorBox.hidden = true;
            btn.disabled = true;
            try {
              const data = await api("/api/admin/users", {
                method: "POST",
                body: {
                  username: $("#cu-username").value.trim(),
                  display_name: $("#cu-name").value.trim(),
                  role: $("#cu-role").value,
                  agents: readSelectedAgents(),
                  quota: {
                    monthly_tokens: Number($("#cu-quota-tokens").value || 0),
                    monthly_requests: Number($("#cu-quota-requests").value || 0),
                  },
                  password: $("#cu-password").value,
                },
              });
              closeModal();
              await loadUsers();
              showGeneratedPassword(data.initial_password, data.user);
            } catch (err) {
              errorBox.textContent = err.localized();
              errorBox.hidden = false;
            } finally {
              btn.disabled = false;
            }
          },
        },
      ],
    });
  }

  function showGeneratedPassword(password, user) {
    const name = user ? `@${user.username}` : "";
    openModal({
      title: s("newPasswordShown"),
      body: `<p class="muted-block">${escapeHtml(
        state.lang === "fa"
          ? `گذرواژهٔ نخستین برای ${name}. کاربر در نخستین ورود باید آن را تغییر دهد.`
          : `Initial password for ${name}. The user must change it at first sign-in.`
      )}</p>
      <div class="secret-box"><span>${escapeHtml(password)}</span>
        <button class="btn btn-sm" id="btn-copy-secret">${escapeHtml(s("copy"))}</button></div>`,
      footer: [{ label: s("close"), className: "btn-primary", onClick: closeModal }],
    });
    $("#btn-copy-secret").addEventListener("click", () => copyToClipboard(password));
  }

  function openEditUser(user) {
    const body = `
      <div id="eu-error" class="form-error" hidden></div>
      <label class="field"><span>${escapeHtml(s("displayName"))}</span><input id="eu-name" value="${escapeHtml(user.display_name || "")}" /></label>
      <label class="field"><span>${escapeHtml(s("role"))}</span>
        <select id="eu-role">
          <option value="member" ${user.is_admin ? "" : "selected"}>${escapeHtml(s("member"))}</option>
          <option value="admin" ${user.is_admin ? "selected" : ""}>${escapeHtml(s("admin"))}</option>
        </select></label>
      <div class="field"><span>${escapeHtml(s("agentAccess"))}</span><div class="checklist">${agentOptions(user.agents || [])}</div></div>
      <label class="field"><span>${escapeHtml(s("quotaTokens"))}</span><input id="eu-quota-tokens" type="number" min="0" step="1000" value="${Number(user.quota && user.quota.monthly_tokens) || 0}" /></label>
      <label class="field"><span>${escapeHtml(s("quotaRequests"))}</span><input id="eu-quota-requests" type="number" min="0" step="10" value="${Number(user.quota && user.quota.monthly_requests) || 0}" /></label>`;
    openModal({
      title: `${s("edit")} — @${user.username}`,
      body,
      footer: [
        { label: s("cancel"), className: "btn-ghost", onClick: closeModal },
        {
          label: s("saveChanges"),
          className: "btn-primary",
          onClick: async (btn) => {
            const errorBox = $("#eu-error");
            errorBox.hidden = true;
            btn.disabled = true;
            try {
              await api(`/api/admin/users/${user.id}`, {
                method: "PATCH",
                body: {
                  display_name: $("#eu-name").value.trim(),
                  role: $("#eu-role").value,
                  agents: readSelectedAgents(),
                  quota: {
                    monthly_tokens: Number($("#eu-quota-tokens").value || 0),
                    monthly_requests: Number($("#eu-quota-requests").value || 0),
                  },
                },
              });
              closeModal();
              await loadUsers();
              toast(state.lang === "fa" ? "تغییرها ذخیره شد." : "Changes saved.");
            } catch (err) {
              errorBox.textContent = err.localized();
              errorBox.hidden = false;
            } finally {
              btn.disabled = false;
            }
          },
        },
      ],
    });
  }

  function openResetPassword(user) {
    openModal({
      title: `${s("resetTitle")} — @${user.username}`,
      body: `<p class="muted-block">${escapeHtml(s("resetNote"))}</p>
        <div id="rp-error" class="form-error" hidden></div>
        <label class="field"><span>${escapeHtml(s("initialPassword"))}</span>
          <input id="rp-password" type="text" spellcheck="false" /></label>`,
      footer: [
        { label: s("cancel"), className: "btn-ghost", onClick: closeModal },
        {
          label: s("resetPassword"),
          className: "btn-primary",
          onClick: async (btn) => {
            const errorBox = $("#rp-error");
            errorBox.hidden = true;
            btn.disabled = true;
            try {
              const data = await api(`/api/admin/users/${user.id}/password`, {
                method: "POST",
                body: { password: $("#rp-password").value },
              });
              await loadUsers();
              showGeneratedPassword(data.password, user);
            } catch (err) {
              errorBox.textContent = err.localized();
              errorBox.hidden = false;
            } finally {
              btn.disabled = false;
            }
          },
        },
      ],
    });
  }

  async function loadUsageTab() {
    const data = await api("/api/admin/usage");
    const items = data.items || [];
    state.adminUsers = items.map((item) => ({
      id: item.user_id,
      username: item.username,
      display_name: item.display_name,
      role: item.role,
      active: item.active,
      quota: item.quota,
      usage: item.usage,
      agents: [],
      is_admin: item.role === "admin",
    }));
    const maxTokens = Math.max(
      1,
      ...items.map((item) => Math.max(Number(item.usage.total_tokens || 0), Number((item.quota || {}).monthly_tokens || 0)))
    );
    const rows = items
      .map((item) => {
        const tokens = Number(item.usage.total_tokens || 0);
        const quota = Number((item.quota || {}).monthly_tokens || 0);
        const reference = quota > 0 ? quota : maxTokens;
        const percent = Math.min(100, Math.round((tokens / Math.max(1, reference)) * 100));
        return `<div class="usage-row ${item.over_quota ? "over" : ""}" data-user="${escapeHtml(item.user_id)}">
          <div><div>${escapeHtml(item.display_name || item.username)}</div><small class="muted-block">@${escapeHtml(item.username)}</small></div>
          <div class="bar"><span style="width:${percent}%"></span></div>
          <div style="display:grid;gap:4px;justify-items:end">
            <span class="num">${fmtNum(tokens)}${quota ? ` / ${fmtNum(quota)}` : ""}</span>
            <button class="btn btn-sm" data-quota="${escapeHtml(item.user_id)}">${escapeHtml(s("adjustQuota"))}</button>
          </div>
        </div>`;
      })
      .join("");
    $("#admin-usage").innerHTML = `
      <div class="panel">
        <div class="panel-head"><div><h3>${escapeHtml(s("usage"))}</h3>
        <p>${escapeHtml(
          state.lang === "fa"
            ? "مصرف توکن هر کاربر در ماه جاری. اگر مصرف کسی بالا رفت، سقف او را پایین بیاورید."
            : "Token usage per user this month. Lower a ceiling to cap a heavy consumer."
        )}</p></div></div>
        ${rows || `<div class="empty-state">${escapeHtml(state.lang === "fa" ? "داده‌ای نیست." : "No data.")}</div>`}
      </div>`;
    $$("[data-quota]").forEach((button) => {
      button.addEventListener("click", () => openQuota(button.dataset.quota));
    });
  }

  function openQuota(userId) {
    const user = state.adminUsers.find((item) => item.id === userId);
    if (!user) return;
    openModal({
      title: `${s("adjustQuota")} — @${user.username}`,
      body: `<div id="q-error" class="form-error" hidden></div>
        <label class="field"><span>${escapeHtml(s("quotaTokens"))}</span>
          <input id="q-tokens" type="number" min="0" step="1000" value="${Number((user.quota || {}).monthly_tokens) || 0}" /></label>
        <label class="field"><span>${escapeHtml(s("quotaRequests"))}</span>
          <input id="q-requests" type="number" min="0" step="10" value="${Number((user.quota || {}).monthly_requests) || 0}" /></label>`,
      footer: [
        { label: s("cancel"), className: "btn-ghost", onClick: closeModal },
        {
          label: s("save"),
          className: "btn-primary",
          onClick: async (btn) => {
            btn.disabled = true;
            try {
              await api(`/api/admin/users/${userId}`, {
                method: "PATCH",
                body: {
                  quota: {
                    monthly_tokens: Number($("#q-tokens").value || 0),
                    monthly_requests: Number($("#q-requests").value || 0),
                  },
                },
              });
              closeModal();
              await loadUsageTab();
            } catch (err) {
              const box = $("#q-error");
              box.textContent = err.localized();
              box.hidden = false;
            } finally {
              btn.disabled = false;
            }
          },
        },
      ],
    });
  }

  async function loadAuditTab() {
    const data = await api("/api/admin/audit?limit=150");
    const items = data.items || [];
    $("#admin-audit").innerHTML = `
      <div class="panel">
        <div class="panel-head"><div><h3>${escapeHtml(s("audit"))}</h3>
        <p>${escapeHtml(state.lang === "fa" ? "ثبت فقط‌افزودنی اقدام‌های حساس" : "Append-only trail of sensitive actions")}</p></div></div>
        <div class="audit-list">
          ${
            items.length
              ? items
                  .map(
                    (entry) => `<div class="audit-item">
                      <span>${escapeHtml(fmtTime(Number(entry.ts) * 1000))}</span>
                      <code>${escapeHtml(entry.action || "")}</code>
                      <span>${escapeHtml(entry.actor || "")} → ${escapeHtml(entry.target || "")}</span>
                    </div>`
                  )
                  .join("")
              : `<div class="empty-state">${escapeHtml(state.lang === "fa" ? "موردی ثبت نشده." : "Nothing recorded yet.")}</div>`
          }
        </div>
      </div>`;
  }

  // ---------------------------------------------------------------- boot
  async function boot() {
    applyLang();
    bindTemplateControls();
    try {
      await enterApp();
    } catch (_) {
      showView("login");
      $("#view-app").hidden = true;
      $("#view-login").hidden = false;
    }
  }

  boot();
})();
