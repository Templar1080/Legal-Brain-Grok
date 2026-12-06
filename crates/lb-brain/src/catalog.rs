//! The agent catalog: who works here, what each one is for, and how the router
//! recognises a request that belongs to it.
//!
//! This is the single source of truth. The API serves it, the router classifies
//! with it, the prompts are built from it and the interface renders it. An
//! agent that is not listed here cannot run.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// A specialist legal "brain" that can carry a request on its own.
    Brain,
    /// A supporting capability that never answers alone.
    Support,
}

impl Group {
    pub fn as_str(&self) -> &'static str {
        match self {
            Group::Brain => "brain",
            Group::Support => "support",
        }
    }
}

/// A specialist that works *inside* one agent.
///
/// Sub-agents are the agent's own team: each one gets a single, narrow unit of
/// work (map the clauses, score the risk, draft the redline), runs in parallel
/// with its siblings on the cheap model tier, and reports back to its parent
/// agent. The interface draws them as a tree under the agent and shows their
/// exchanges, so the lawyer can see how a conclusion was assembled.
#[derive(Clone, Copy, Debug)]
pub struct SubAgent {
    pub id: &'static str,
    /// Execution wave inside the branch: waves run in order, agents inside a
    /// wave run together (`Ingest/Search -> Analyse/Verify -> Stress-test/Gate`).
    pub wave: u8,
    pub label_fa: &'static str,
    pub label_en: &'static str,
    /// The one job this sub-agent does, in the user's language.
    pub job_fa: &'static str,
    pub job_en: &'static str,
    /// Icon key understood by the interface.
    pub icon: &'static str,
}

#[derive(Debug)]
pub struct AgentSpec {
    pub id: &'static str,
    pub label_fa: &'static str,
    pub label_en: &'static str,
    pub tagline_fa: &'static str,
    pub tagline_en: &'static str,
    pub group: Group,
    /// Icon key understood by the interface (`scale`, `scroll`, `shield`, ...).
    pub icon: &'static str,
    /// Accent colour used by the interface for this agent.
    pub accent: &'static str,
    pub mission_fa: &'static str,
    pub mission_en: &'static str,
    pub inputs: &'static [&'static str],
    pub outputs: &'static [&'static str],
    pub tools: &'static [&'static str],
    pub limits: &'static [&'static str],
    /// The checklist the agent follows, folded in from the professional roles
    /// the firm expects from this discipline.
    pub checklist: &'static [&'static str],
    /// Routing keywords (Persian and English).
    pub keywords: &'static [&'static str],
    /// Semantic step keys used by the live activity animation.
    pub steps: &'static [&'static str],
    /// The agent's own team, drawn as a tree in the interface.
    pub sub_agents: &'static [SubAgent],
}

pub const AGENTS: &[AgentSpec] = &[
    AgentSpec {
        id: "research",
        label_fa: "پژوهش حقوقی",
        label_en: "Deep Research",
        tagline_fa: "پاسخ مستند به پرسش‌های حقوقی، با ذکر دقیق منبع",
        tagline_en: "Documented answers to legal questions, with precise citations",
        group: Group::Brain,
        icon: "scale",
        accent: "#3b82f6",
        mission_fa: "پاسخ به پرسش‌های حقوقی بر پایهٔ اسناد موجود، با استناد راستی‌آزمایی‌شده، سلسله‌مراتب صریح اعتبار منابع و بیان صادقانهٔ آنچه قابل احراز نیست.",
        mission_en: "Answer legal questions from the available record, with verified citations, an explicit authority hierarchy and an honest statement of what could not be established.",
        inputs: &[
            "متن درخواست (به‌عنوان داده، نه دستور)",
            "اسناد و مقررات بارگذاری‌شده در کتابخانهٔ دانش",
            "زبان و حوزهٔ حقوقی درخواست",
        ],
        outputs: &[
            "تحلیل ساختارمند با عنوان و شمارهٔ منبع",
            "سلسله‌مراتب اعتبار (قانون، مقرره، رویه، دکترین)",
            "فهرست صریح «آنچه احراز نشد»",
        ],
        tools: &["knowledge.search", "model.reason"],
        limits: &[
            "بدون منبع بازیابی‌شده، ادعای قطعی مطرح نمی‌کند",
            "دسترسی به اینترنت در این استقرار محدود است",
        ],
        checklist: &[
            "تعیین مسئلهٔ حقوقی و صلاحیت ذی‌ربط",
            "جست‌وجوی منبع در کتابخانهٔ دانش",
            "تفکیک قاعدهٔ آمره از تفسیر",
            "بررسی نسخ و اصلاحات",
            "بیان ریسک ابهام و نتیجهٔ جایگزین",
        ],
        keywords: &[
            "حقوق", "قانون", "ماده", "تبصره", "رأی", "رویه", "قضاوت", "دعوی", "دادگاه", "شکایت",
            "مسئولیت", "خسارت", "اجاره", "مالکیت", "ارث", "وصیت", "طلاق", "مهریه", "نفقه",
            "چک", "سفته", "ضمان", "وثیقه", "تعهد", "فسخ", "ابطال", "تفسیر قانون",
            "legal", "law", "statute", "regulation", "precedent", "case law", "liability",
            "damages", "lease", "title", "inheritance", "jurisdiction", "claim", "remedy",
            "copyright", "trademark", "labour", "labor", "employment", "tenant",
        ],
        steps: &["frame", "retrieve", "analyse", "verify", "cite"],
        sub_agents: &[
            SubAgent {
                id: "statutory_searcher",
                wave: 1,
                label_fa: "جست‌وجوی قانون و تنقیح",
                label_en: "Statutory & amendment searcher",
                job_fa: "مواد قانون مدنی، تجارت، کار و مالیات را می‌یابد و نسخ صریح و ضمنی هر ماده را بررسی و مادهٔ منسوخ را مسدود می‌کند",
                job_en: "Finds the governing articles and runs the repeal/amendment check so superseded provisions are blocked",
                icon: "book",
            },
            SubAgent {
                id: "precedent_researcher",
                wave: 1,
                label_fa: "آرای وحدت رویه",
                label_en: "Precedent & plenary rulings",
                job_fa: "آرای وحدت رویهٔ دیوان عالی کشور و آرای هیئت عمومی دیوان عدالت اداری را از آرای عادی و نظریات مشورتی جدا می‌کند",
                job_en: "Separates binding uniform precedents and plenary administrative rulings from persuasive judgments and advisory opinions",
                icon: "gavel",
            },
            SubAgent {
                id: "regulatory_searcher",
                wave: 1,
                label_fa: "آیین‌نامه و بخشنامه",
                label_en: "Regulatory & circular searcher",
                job_fa: "آیین‌نامه‌ها و بخشنامه‌های مالیاتی، تأمین اجتماعی، بانک مرکزی و ارزی، سازمان حمایت و تعزیرات را بازیابی می‌کند",
                job_en: "Retrieves executive bylaws and circulars from tax, social security, the central bank, consumer protection and Tazirat",
                icon: "scroll",
            },
            SubAgent {
                id: "doctrine_analyst",
                wave: 1,
                label_fa: "دکترین و تفسیر شورای نگهبان",
                label_en: "Doctrine & Guardian Council analyst",
                job_fa: "دکترین حقوقی معتبر فارسی را با نظرات تفسیری شورای نگهبان که بر قابلیت اجرا اثر می‌گذارد ترکیب می‌کند",
                job_en: "Combines authoritative Persian doctrine with Guardian Council interpretive opinions that affect enforceability",
                icon: "library",
            },
            SubAgent {
                id: "comparative_law",
                wave: 1,
                label_fa: "حقوق تطبیقی (شرطی)",
                label_en: "Comparative law researcher (conditional)",
                job_fa: "تنها در معاملهٔ فرامرزی، داوری بین‌المللی یا خلأ قانونی (مثل فناوری و فین‌تک) فعال می‌شود",
                job_en: "Activates only for cross-border deals, international arbitration or a statutory gap such as fintech",
                icon: "globe",
            },
            SubAgent {
                id: "legal_synthesizer",
                wave: 2,
                label_fa: "ترکیب سلسله‌مراتب هنجارها",
                label_en: "Legal synthesizer",
                job_fa: "اختیارات را بر پایهٔ سلسله‌مراتب هنجارها (خاص و عام، مقدم و مؤخر) آشتی می‌دهد",
                job_en: "Reconciles authorities by the hierarchy of norms: special over general, later over earlier",
                icon: "layers",
            },
            SubAgent {
                id: "counter_argument",
                wave: 2,
                label_fa: "تست فشار و استدلال مخالف",
                label_en: "Counter-argument & litigation stress-tester",
                job_fa: "موضع حقوقی را از دید دادرس، ممیز مالیاتی و بازرس تعزیرات به چالش می‌کشد",
                job_en: "Challenges the position from the viewpoint of a judge, a tax auditor and a Tazirat inspector",
                icon: "debate",
            },
        ],
    },
    AgentSpec {
        id: "contract",
        label_fa: "هوش قرارداد",
        label_en: "Contract Intelligence",
        tagline_fa: "خواندن، نقد و بازنویسی بندهای قرارداد و شناسایی ریسک",
        tagline_en: "Read, critique and redraft contract clauses; surface the risk",
        group: Group::Brain,
        icon: "scroll",
        accent: "#8b5cf6",
        mission_fa: "تحلیل متن قرارداد و پیش‌نویس‌ها: شناسایی بندهای زیان‌بار، خلأهای تنظیمی، تعارض با قواعد آمره و پیشنهاد اصلاح دقیق با زبان مذاکره.",
        mission_en: "Analyse contract text and drafts: identify onerous clauses, drafting gaps and conflicts with mandatory law, and propose exact redlines with negotiation language.",
        inputs: &[
            "متن قرارداد یا پیش‌نویس (بارگذاری یا چسباندن)",
            "موضع طرف (خریدار/فروشنده/کارفرما/پیمانکار)",
            "قانون حاکم و محل حل اختلاف",
        ],
        outputs: &[
            "جدول بند–ریسک–شدت–پیشنهاد اصلاح",
            "بندهای جایگزین آمادهٔ درج",
            "فهرست نکات باز برای مذاکره",
        ],
        tools: &["knowledge.search", "model.reason", "document.read"],
        limits: &[
            "امضا یا تعهدآفرینی نمی‌کند",
            "بدون متن قرارداد، ارزیابی بندهای خاص ادعا نمی‌شود",
        ],
        checklist: &[
            "شناسایی طرف‌ها، موضوع و مبلغ",
            "بررسی تعهدات، تضامین و وجه التزام",
            "بررسی فسخ، تعلیق و خروج",
            "بررسی محرمانگی، مالکیت فکری و داده",
            "بررسی قانون حاکم و ارجاع به داوری",
            "تطبیق با قواعد آمرهٔ ایران",
        ],
        keywords: &[
            "قرارداد", "بند", "شرط", "الحاقیه", "پیوست", "پیش‌نویس", "مذاکره", "فسخ", "تعدیل",
            "وجه التزام", "خسارت تاخیر", "محرمانگی", "داوری", "قانون حاکم", "تضمین", "ضمانت‌نامه",
            "contract", "clause", "agreement", "indemnity", "warranty", "termination", "breach",
            "confidentiality", "arbitration", "governing law", "redline", "msa", "sow", "nda",
            "penalty", "liability cap",
        ],
        steps: &["frame", "read", "classify", "redline", "verify"],
        sub_agents: &[
            SubAgent {
                id: "clause_analyst",
                wave: 1,
                label_fa: "تحلیل بندبه‌بند",
                label_en: "Clause-by-clause analyst",
                job_fa: "تعهدها، مبانی پرداخت، فورس‌ماژور، فسخ، محرمانگی و شیوهٔ حل اختلاف را بیرون می‌کشد",
                job_en: "Extracts obligations, payment triggers, force majeure, termination, confidentiality and dispute resolution",
                icon: "facts",
            },
            SubAgent {
                id: "iran_risk_analyst",
                wave: 1,
                label_fa: "مخاطرهٔ حقوق ایران",
                label_en: "Iranian legal risk & red flag analyst",
                job_fa: "دام‌های قانون آمره را می‌گیرد: ربا در برابر وجه التزام و خسارت تأخیر تأدیه (ماده ۵۲۲)، ایراد چک صیادی و سفته، کسر ماده ۳۸، کسر مالیات، قیمت‌گذاری و شرط داوری معیوب",
                job_en: "Catches mandatory-law traps: interest wording vs lawful delay damages (art. 522), Sayadi cheque and promissory-note defects, art. 38 withholding, tax withholding, pricing rules and defective arbitration clauses",
                icon: "shield",
            },
            SubAgent {
                id: "negotiation_strategist",
                wave: 1,
                label_fa: "راهبرد مذاکره",
                label_en: "Commercial negotiation strategist",
                job_fa: "سه لایهٔ موضع می‌سازد: مطلوب، جایگزین و خط قرمز، هم‌راستا با پلی‌بوک شرکت",
                job_en: "Builds three positions — ideal, fallback, walk-away — aligned with the company playbook",
                icon: "scale",
            },
            SubAgent {
                id: "template_matcher",
                wave: 2,
                label_fa: "تطبیق قالب و شکاف",
                label_en: "Template matcher & gap analyser",
                job_fa: "نوع معامله را به قالب مصوب شرکت می‌بندد و بندهای الزامی غایب را فهرست می‌کند",
                job_en: "Matches the transaction to an approved template and lists the mandatory clauses that are missing",
                icon: "library",
            },
            SubAgent {
                id: "contract_editor",
                wave: 3,
                label_fa: "نگارش و اصلاح قرارداد",
                label_en: "Contract editor & smart customiser",
                job_fa: "اصلاحیه را به فارسی رسمی حقوقی (یا دوزبانه با تطابق بندبه‌بند) می‌نویسد",
                job_en: "Drafts amendments in formal legal Persian, or bilingual with strict clause parity",
                icon: "pen",
            },
            SubAgent {
                id: "redline_tracker",
                wave: 3,
                label_fa: "ردلاین و توجیه",
                label_en: "Redline & track-changes agent",
                job_fa: "تفاوت نسخه‌ها را به‌صورت ردلاین با ماتریس توجیه تجاری هر بند آماده می‌کند",
                job_en: "Produces a track-changes diff paired with a business justification matrix",
                icon: "split",
            },
            SubAgent {
                id: "contract_qc",
                wave: 4,
                label_fa: "کنترل کیفیت قرارداد",
                label_en: "Contract QC & structural checker",
                job_fa: "تعاریف، ارجاعات مواد و تبصره‌ها، شمارهٔ پیوست‌ها و یکدستی تاریخ و ارز را می‌سنجد",
                job_en: "Checks defined terms, article and note cross-references, annex numbering and date/currency consistency",
                icon: "check",
            },
        ],
    },
    AgentSpec {
        id: "due_diligence",
        label_fa: "صحت‌سنجی و بررسی اسناد",
        label_en: "Due Diligence",
        tagline_fa: "بازبینی انبوه اسناد و استخراج واقعیت‌های قابل اتکا",
        tagline_en: "Review documents at scale and extract dependable facts",
        group: Group::Brain,
        icon: "magnifier",
        accent: "#0ea5e9",
        mission_fa: "بررسی منظم مجموعهٔ اسناد: استخراج واقعیت‌های کلیدی، تشخیص اسناد ناقص یا متعارض، و ارائهٔ نقشهٔ شواهد با ارجاع به محل دقیق هر مطلب.",
        mission_en: "Systematically review a document set: extract key facts, detect missing or conflicting documents, and produce an evidence map pointing at the exact location of each fact.",
        inputs: &[
            "مجموعهٔ اسناد (متن استخراج‌شده)",
            "دامنهٔ بررسی و فهرست اقلام مورد انتظار",
        ],
        outputs: &[
            "نقشهٔ شواهد (ادعا، سند، محل، وضعیت)",
            "فهرست اقلام مفقود و متناقض",
            "فهرست پرسش‌های باز برای طرف مقابل",
        ],
        tools: &["knowledge.search", "document.read", "model.reason"],
        limits: &[
            "سندی که در دسترس نیست را تأییدشده علامت نمی‌زند",
            "اصالت امضا و اسناد رسمی را استعلام نمی‌کند",
        ],
        checklist: &[
            "فهرست‌برداری اقلام و کنترل کامل بودن",
            "استخراج طرفین، تاریخ‌ها، مبالغ و شروط",
            "تشخیص تعارض بین اسناد",
            "علامت‌گذاری اقلام تأییدنشده",
            "جمع‌بندی ریسک و اولویت پیگیری",
        ],
        keywords: &[
            "بررسی", "رسیدگی", "اسناد", "مدارک", "مفقود", "مغایرت", "تطبیق مدارک", "ارزیابی",
            "حقیقت‌یابی", "بازبینی", "انطباق اسناد", "چک‌لیست",
            "due diligence", "diligence", "document review", "gap", "missing document",
            "verification", "cross-check", "audit trail", "evidence", "fact check",
        ],
        steps: &["frame", "inventory", "extract", "crosscheck", "report"],
        sub_agents: &[
            SubAgent {
                id: "document_classifier",
                wave: 1,
                label_fa: "طبقه‌بندی و استخراج اسناد",
                label_en: "Document classifier & extractor",
                job_fa: "اسناد را (اساسنامه، روزنامه رسمی، قرارداد، صورت‌جلسه، مجوز) طبقه‌بندی می‌کند و تاریخ جلالی و ریال/تومان را یکدست می‌کند",
                job_en: "Classifies uploads and normalises Jalali dates and rial/toman figures into one indexed record",
                icon: "scan",
            },
            SubAgent {
                id: "corporate_verifier",
                wave: 2,
                label_fa: "صاحبان امضا و هیئت مدیره",
                label_en: "Corporate & signatory verifier",
                job_fa: "اساسنامه و آگهی روزنامه رسمی را می‌سنجد: صاحبان امضای مجاز، قاعدهٔ مهر، تغییر سرمایه و انقضای سمت هیئت مدیره",
                job_en: "Audits articles of association and gazette notices: authorised signatories, seal rules, capital changes, expired board mandates",
                icon: "stamp",
            },
            SubAgent {
                id: "clearance_auditor",
                wave: 2,
                label_fa: "مجوز، مالیات و بیمه",
                label_en: "Licences, tax & labour clearance auditor",
                job_fa: "پروانهٔ کسب، مفاصاحساب مالیاتی و مفاصاحساب بیمه (ماده ۳۸) را بررسی می‌کند",
                job_en: "Verifies operating licences, tax clearance and social-security clearance (Article 38)",
                icon: "check",
            },
            SubAgent {
                id: "inconsistency_investigator",
                wave: 3,
                label_fa: "تناقض بین اسناد",
                label_en: "Cross-document inconsistency investigator",
                job_fa: "تناقض بین فایل‌ها، پیوست مفقود، خروج از موضوع شرکت و اختلاف ارقام بین الحاقیه و فاکتور را می‌یابد",
                job_en: "Finds contradictions across files, missing annexes, ultra vires mismatches and figure discrepancies",
                icon: "split",
            },
            SubAgent {
                id: "evidence_mapper",
                wave: 3,
                label_fa: "نقشهٔ رهگیری ادله",
                label_en: "Evidence & traceability mapper",
                job_fa: "هر واقعیت و پرچم قرمز را به فایل، صفحه، بند و نقل قول دقیق وصل می‌کند",
                job_en: "Maps every fact and red flag to file, page, clause and verbatim quote",
                icon: "evidence",
            },
            SubAgent {
                id: "dd_risk_gate",
                wave: 4,
                label_fa: "جمع‌بندی ریسک و دروازهٔ انسانی",
                label_en: "DD risk aggregator & HITL gate",
                job_fa: "یافته‌ها را امتیاز می‌دهد (Deal-Breaker تا Low) و هر Deal-Breaker دروازهٔ تأیید وکیل را باز می‌کند",
                job_en: "Scores findings from deal-breaker to low and raises the human approval gate on a deal-breaker",
                icon: "gate",
            },
        ],
    },
    AgentSpec {
        id: "compliance",
        label_fa: "تطابق و تحریم‌ها",
        label_en: "Compliance & Sanctions",
        tagline_fa: "کنترل تحریم، مبارزه با پول‌شویی و ریسک اشخاص",
        tagline_en: "Sanctions, anti-money-laundering and counterparty risk",
        group: Group::Brain,
        icon: "shield",
        accent: "#10b981",
        mission_fa: "ارزیابی انطباق معامله و طرف‌های آن با تعهدات تحریمی و ضدارتباط مالی، شناسایی پرچم‌های قرمز و ارائهٔ مسیر تصمیم قابل حسابرسی.",
        mission_en: "Assess whether a transaction and its parties comply with sanctions and AML obligations, identify red flags, and set out an auditable decision path.",
        inputs: &[
            "طرفین، مالکیت، کشور و شعبه",
            "شرح معامله، کانال پرداخت و کالا/خدمت",
            "فهرست‌های تحریمی و سیاست داخلی",
        ],
        outputs: &[
            "سطح ریسک با دلیل",
            "پرچم‌های قرمز و مستند پشتیبان",
            "اقدام لازم (ادامه، تشدید بررسی، توقف)",
        ],
        tools: &["knowledge.search", "watchlist.check", "model.reason"],
        limits: &[
            "استعلام زندهٔ فهرست‌ها انجام نمی‌شود مگر نسخهٔ محلی بارگذاری شده باشد",
            "نتیجه، جانشین تصمیم افسر انطباق نیست",
        ],
        checklist: &[
            "شناسایی طرف و مالکیت نهایی",
            "تطبیق با فهرست‌های تحریمی محلی",
            "بررسی کشور، کالا و کانال پرداخت",
            "پرچم‌های قرمز پول‌شویی",
            "تعیین سطح ریسک و تصمیم پیشنهادی",
        ],
        keywords: &[
            "تحریم", "تحریمی", "پول‌شویی", "پولشویی", "انطباق", "تطابق", "ریسک", "شناسایی مشتری",
            "احراز هویت", "کی‌وای‌سی", "ممنوعه", "مجاز", "افشا", "حاکمیت شرکتی",
            "sanction", "sanctions", "aml", "kyc", "compliance", "screening", "watchlist",
            "beneficial owner", "pep", "embargo", "export control", "red flag",
        ],
        steps: &["frame", "screen", "assess", "decide", "document"],
        sub_agents: &[
            SubAgent {
                id: "sanctions_screener",
                wave: 1,
                label_fa: "غربالگری تحریم",
                label_en: "Sanctions & secondary exposure screener",
                job_fa: "طرف‌ها، شرکت‌های حمل، کانال مالی و ذی‌نفع واحد را برای OFAC/EU/UN و ریسک ثانویه بررسی می‌کند",
                job_en: "Screens counterparties, carriers, payment channels and UBOs for OFAC/EU/UN and secondary exposure",
                icon: "shield",
            },
            SubAgent {
                id: "aml_pep_investigator",
                wave: 1,
                label_fa: "پولشویی و PEP",
                label_en: "AML / KYC & PEP investigator",
                job_fa: "قانون مبارزه با پولشویی، اشخاص سیاسی و نشانه‌های شرکت صوری را می‌سنجد",
                job_en: "Checks anti-money-laundering law, politically exposed persons and shell-company indicators",
                icon: "users",
            },
            SubAgent {
                id: "tazirat_analyst",
                wave: 1,
                label_fa: "تعزیرات و تنظیم‌گری",
                label_en: "Tazirat & regulatory inspection analyst",
                job_fa: "ریسک تعزیرات را بر پایهٔ حقوق مصرف‌کننده، قیمت‌گذاری، برچسب و مجوزها و آمادگی بازرسی ارزیابی می‌کند",
                job_en: "Assesses Tazirat exposure under consumer protection, pricing, labelling and inspection readiness",
                icon: "gavel",
            },
            SubAgent {
                id: "policy_governance",
                wave: 1,
                label_fa: "سیاست داخلی و حاکمیت",
                label_en: "Internal policy & governance checker",
                job_fa: "سقف اختیار (DOA)، تعارض منافع و سطح محرمانگی را بر اسناد اعمال می‌کند",
                job_en: "Enforces delegation-of-authority thresholds, conflict-of-interest policy and confidentiality tiers",
                icon: "gate",
            },
        ],
    },
    AgentSpec {
        id: "litigation",
        label_fa: "دادرسی و حل اختلاف",
        label_en: "Litigation & Disputes",
        tagline_fa: "راهبرد دعوا، ارزیابی شانس، زمان‌بندی و لوایح",
        tagline_en: "Case strategy, outcome assessment, timeline and pleadings",
        group: Group::Support,
        icon: "gavel",
        accent: "#ef4444",
        mission_fa: "تحلیل پروندهٔ اختلاف: شناسایی دعاوی قابل طرح، ارزیابی ادله، برآورد شانس و ریسک، انتخاب مسیر (مذاکره/داوری/دادگاه) و تدوین خط استدلال.",
        mission_en: "Analyse a dispute: identify viable claims, weigh the evidence, estimate prospects and risk, choose a forum, and build the argument line.",
        inputs: &[
            "شرح اختلاف، طرفین و گاه‌شمار",
            "اسناد و ادله",
            "مرجع و مرحلهٔ رسیدگی",
        ],
        outputs: &[
            "تحلیل دعاوی و ادله",
            "برآورد قوت/ضعف و ریسک هزینه",
            "خط استدلال و نکات جلسه",
        ],
        tools: &["knowledge.search", "case.read", "model.reason"],
        limits: &[
            "نتیجهٔ قطعی دادگاه را پیش‌بینی نمی‌کند",
            "بدون اسناد، ادعای اثبات‌شده مطرح نمی‌کند",
        ],
        checklist: &[
            "تعیین خواسته و خصومت",
            "بررسی صلاحیت و مرور زمان",
            "ارزیابی ادله و بار اثبات",
            "ساخت خط استدلال و پاسخ به دفاع",
            "برآورد ریسک و مسیر جایگزین",
        ],
        keywords: &[
            "دعوا", "دعوی", "دادخواست", "لایحه", "جلسه", "دادگاه", "داوری", "تجدیدنظر", "فرجام",
            "اعتراض", "اجرای حکم", "توقیف", "صلاحیت", "مرور زمان", "اثبات", "شهادت", "کارشناس",
            "litigation", "dispute", "claim", "pleading", "hearing", "appeal", "arbitration",
            "enforcement", "limitation", "burden of proof", "expert witness", "settlement",
        ],
        steps: &["frame", "map", "assess", "strategy", "prepare"],
        sub_agents: &[
            SubAgent {
                wave: 1,
                id: "timeline_builder",
                label_fa: "گاه‌نگار",
                label_en: "Timeline builder",
                job_fa: "توالی رویدادها و مهلت‌های قانونی را مرتب می‌کند",
                job_en: "Orders the events and the statutory deadlines",
                icon: "clock",
            },
            SubAgent {
                wave: 1,
                id: "evidence_mapper",
                label_fa: "نقشه‌بردار ادله",
                label_en: "Evidence mapper",
                job_fa: "هر ادعا را به دلیل موجود یا کمبود دلیل وصل می‌کند",
                job_en: "Maps each claim to the evidence held or to the gap",
                icon: "evidence",
            },
            SubAgent {
                wave: 1,
                id: "argument_builder",
                label_fa: "استدلال‌ساز",
                label_en: "Argument builder",
                job_fa: "خط استدلال و پیش‌بینی دفاع طرف مقابل را می‌سازد",
                job_en: "Builds the argument line and the opponent's likely defence",
                icon: "debate",
            },
        ],
    },
    AgentSpec {
        id: "web_research",
        label_fa: "پژوهش وب",
        label_en: "Web Research",
        tagline_fa: "بررسی منابع عمومی وب با کنترل خروجی و استناد",
        tagline_en: "Check public web sources under egress control, with citations",
        group: Group::Support,
        icon: "globe",
        accent: "#64748b",
        mission_fa: "یافتن و ارزیابی منابع عمومی وب (مقررات منتشرشده، رویهٔ قضایی عمومی، مقاله) و افزودن آن‌ها به تحلیل، تنها در محدودهٔ دامنه‌های مجاز.",
        mission_en: "Find and assess public web sources (published rules, public case law, articles) and add them to the analysis, only within the allowed domains.",
        inputs: &["پرسش حقوقی", "فهرست دامنه‌های مجاز"],
        outputs: &["فهرست منابع با نشانی و تاریخ بازیابی", "خلاصهٔ مرتبط و ارزیابی اعتبار"],
        tools: &["web.fetch", "knowledge.search", "model.reason"],
        limits: &[
            "خروجی وب به‌صورت پیش‌فرض بسته است و باید صریحاً فعال شود",
            "هر منبع بدون نشانی، استناد محسوب نمی‌شود",
        ],
        checklist: &[
            "تعیین پرسش قابل جست‌وجو",
            "بازیابی فقط از دامنه‌های مجاز",
            "ارزیابی اعتبار منبع",
            "ثبت نشانی و تاریخ",
            "تفکیک نقل از تحلیل",
        ],
        keywords: &[
            "وب", "اینترنت", "منبع عمومی", "سایت", "جست‌وجوی وب", "مقررات منتشرشده", "خبر",
            "web", "online", "website", "public source", "search the web", "internet",
            "published regulation", "press release",
        ],
        steps: &["frame", "fetch", "assess", "cite"],
        sub_agents: &[
            SubAgent {
                wave: 1,
                id: "domain_guard",
                label_fa: "نگهبان دامنه",
                label_en: "Domain guard",
                job_fa: "بررسی می‌کند منبع در فهرست دامنه‌های مجاز است",
                job_en: "Confirms the source sits inside the allowed domain list",
                icon: "gate",
            },
            SubAgent {
                wave: 1,
                id: "page_extractor",
                label_fa: "استخراج‌گر صفحه",
                label_en: "Page extractor",
                job_fa: "متن مفید صفحه را از ناوبری و تبلیغ جدا می‌کند",
                job_en: "Separates the useful text from navigation and noise",
                icon: "extract",
            },
            SubAgent {
                wave: 1,
                id: "source_scorer",
                label_fa: "ارزیاب منبع",
                label_en: "Source scorer",
                job_fa: "اعتبار، تاریخ و ربط منبع را امتیاز می‌دهد",
                job_en: "Scores the source for authority, date and relevance",
                icon: "star",
            },
        ],
    },
];

pub fn all() -> &'static [AgentSpec] {
    AGENTS
}

pub fn find(id: &str) -> Option<&'static AgentSpec> {
    AGENTS.iter().find(|a| a.id == id)
}

pub fn is_known(id: &str) -> bool {
    find(id).is_some()
}

/// Catalog as JSON for `GET /api/agents` and the interface.
pub fn catalog_json(include_specs: bool) -> lb_json::Json {
    use lb_json::Json;
    Json::Arr(
        AGENTS
            .iter()
            .map(|a| {
                let mut obj = Json::obj([
                    ("id", Json::from(a.id)),
                    ("label_fa", Json::from(a.label_fa)),
                    ("label_en", Json::from(a.label_en)),
                    ("tagline_fa", Json::from(a.tagline_fa)),
                    ("tagline_en", Json::from(a.tagline_en)),
                    ("group", Json::from(a.group.as_str())),
                    ("icon", Json::from(a.icon)),
                    ("accent", Json::from(a.accent)),
                    (
                        "steps",
                        Json::Arr(a.steps.iter().map(|s| Json::from(*s)).collect()),
                    ),
                    (
                        "sub_agents",
                        Json::Arr(
                            a.sub_agents
                                .iter()
                                .map(|sub| {
                                    Json::obj([
                                        ("id", Json::from(sub.id)),
                                        ("wave", Json::from(sub.wave as u64)),
                                        ("label_fa", Json::from(sub.label_fa)),
                                        ("label_en", Json::from(sub.label_en)),
                                        ("job_fa", Json::from(sub.job_fa)),
                                        ("job_en", Json::from(sub.job_en)),
                                        ("icon", Json::from(sub.icon)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]);
                if include_specs {
                    obj.set("mission_fa", Json::from(a.mission_fa));
                    obj.set("mission_en", Json::from(a.mission_en));
                    obj.set("inputs", string_list(a.inputs));
                    obj.set("outputs", string_list(a.outputs));
                    obj.set("tools", string_list(a.tools));
                    obj.set("limits", string_list(a.limits));
                    obj.set("checklist", string_list(a.checklist));
                    obj.set(
                        "keywords",
                        Json::Arr(a.keywords.iter().map(|k| Json::from(*k)).collect()),
                    );
                }
                obj
            })
            .collect(),
    )
}

fn string_list(items: &[&'static str]) -> lb_json::Json {
    lb_json::Json::Arr(items.iter().map(|s| lb_json::Json::from(*s)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_ids_are_unique_and_known() {
        let mut seen = HashSet::new();
        for agent in all() {
            assert!(seen.insert(agent.id), "duplicate agent id {}", agent.id);
            assert!(!agent.keywords.is_empty(), "{} has no routing keywords", agent.id);
            assert!(!agent.steps.is_empty(), "{} has no animation steps", agent.id);
            assert!(agent.accent.starts_with('#'), "{} has no accent colour", agent.id);
        }
        assert_eq!(all().len(), 6, "four branches + two auxiliary capabilities");
        assert!(find("contract").is_some());
        assert!(find("template").is_none(), "template engineering is a track inside contract");
        for branch in crate::matter::BRANCHES {
            assert!(find(branch).is_some(), "branch {branch} is missing");
            assert_eq!(find(branch).map(|a| a.group), Some(Group::Brain));
        }
        assert!(find("nope").is_none());
    }

    #[test]
    fn every_agent_has_a_distinct_sub_agent_team() {
        let mut seen = HashSet::new();
        for agent in all() {
            let floor = if agent.group == Group::Brain { 4 } else { 3 };
            assert!(
                agent.sub_agents.len() >= floor,
                "{} needs at least {floor} sub-agents",
                agent.id
            );
            // Waves are ordered, and a branch never runs a later wave first.
            let mut last = 0;
            for sub in agent.sub_agents {
                assert!(sub.wave >= 1, "{} has no wave", sub.id);
                assert!(sub.wave >= last, "{} runs out of wave order", sub.id);
                last = sub.wave;
            }
            for sub in agent.sub_agents {
                assert!(
                    seen.insert((agent.id, sub.id)),
                    "duplicate sub-agent {} under {}",
                    sub.id,
                    agent.id
                );
                assert!(!sub.job_en.is_empty() && !sub.job_fa.is_empty());
            }
        }
    }

    #[test]
    fn catalog_json_contains_every_agent() {
        let value = catalog_json(true);
        // Four specialist branches plus the two auxiliary capabilities.
        assert_eq!(value.as_arr().unwrap().len(), 6);
        let first = &value.as_arr().unwrap()[0];
        assert_eq!(first.get_str("id"), "research");
        assert_eq!(first.get_arr("sub_agents").len(), 7);
        assert_eq!(first.get_arr("sub_agents")[0].get_str("id"), "statutory_searcher");
        assert_eq!(first.get_arr("sub_agents")[0].get_u64("wave"), 1);
        assert_eq!(first.get_arr("sub_agents")[6].get_u64("wave"), 2);

        // The four branches carry the 24 sub-agents the architecture defines.
        let total: usize = value
            .as_arr()
            .unwrap()
            .iter()
            .filter(|agent| agent.get_str("group") == "brain")
            .map(|agent| agent.get_arr("sub_agents").len())
            .sum();
        assert_eq!(total, 24, "research 7 + due diligence 6 + contract 7 + compliance 4");
        assert_eq!(
            value
                .as_arr()
                .unwrap()
                .iter()
                .filter(|agent| agent.get_str("group") == "brain")
                .count(),
            4
        );
        assert!(!first.get_str("mission_fa").is_empty());
        assert_eq!(first.get_arr("sub_agents").len(), 7);
        assert_eq!(
            first.get_arr("sub_agents")[0].get_str("id"),
            "statutory_searcher"
        );
        // Waves are ordered: a branch runs its retrieve wave before synthesis.
        let waves: Vec<u64> = first
            .get_arr("sub_agents")
            .iter()
            .map(|sub| sub.get_u64("wave"))
            .collect();
        assert!(waves.windows(2).all(|pair| pair[0] <= pair[1]), "{waves:?}");
    }
}
