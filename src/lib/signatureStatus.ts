// Single place that decides how a signature is presented, so that no view can
// show green on its own. Trust `status` and `chain_status`; `byte_range_valid`
// only says that the structure is well formed.
import { ShieldAlert, ShieldCheck, ShieldQuestionMark, ShieldX } from "@lucide/svelte";
import type { SignatureInfo } from "./api";
import { msg } from "./i18n";

export type SignatureTone = "trusted" | "caution" | "unknown" | "danger";

/** All texts are whole sentences to be shown with `$t(...)`. */
export interface SignatureVerdict {
  tone: SignatureTone;
  message: string;
  /** Secondary explanation, may be empty. */
  details: string[];
}

/** Ordered from harmless to alarming. */
const SEVERITY: SignatureTone[] = ["trusted", "caution", "unknown", "danger"];

/** Why the certificate of a valid signature is not trusted. */
interface ChainProblem {
  /** The verdict if this is the only problem. */
  message: string;
  /** The same problem mentioned after a more important one. */
  also: string;
  details: string[];
}

const IDENTITY_UNKNOWN = {
  message: msg("Belge imzalandıktan sonra değişmemiş, ancak sertifikanın kime ait olduğu bu bilgisayarda doğrulanamadı."),
  also: msg("Ayrıca sertifikanın kime ait olduğu bu bilgisayarda doğrulanamadı."),
};

function chainProblem(sig: SignatureInfo): ChainProblem | null {
  switch (sig.chain_status) {
    case "trusted":
      return null;
    case "untrusted_root":
      return {
        ...IDENTITY_UNKNOWN,
        details: [
          msg("Sertifikayı veren kurum bu bilgisayarda güvenilir olarak tanımlı değil veya sertifika kendinden imzalı."),
        ],
      };
    case "incomplete_chain":
      return {
        ...IDENTITY_UNKNOWN,
        details: [msg("Sertifikayı veren kurumun sertifikası ne belgede ne de bu bilgisayarda bulunuyor.")],
      };
    case "expired":
      return {
        message: msg("Belge imzalandıktan sonra değişmemiş, ancak imzalayanın sertifikası bugün geçerlilik süresi içinde değil."),
        also: msg("Ayrıca imzalayanın sertifikası bugün geçerlilik süresi içinde değil."),
        details: [msg("İmza atıldığı sırada geçerli olup olmadığı denetlenmedi.")],
      };
    case "wrong_usage":
      return {
        message: msg("Belge imzalandıktan sonra değişmemiş, ancak kullanılan sertifika belge imzalamak için verilmemiş."),
        also: msg("Ayrıca kullanılan sertifika belge imzalamak için verilmemiş."),
        details: [],
      };
    default:
      return { ...IDENTITY_UNKNOWN, details: [msg("Windows bu sertifikaya güvenmiyor.")] };
  }
}

export function signatureVerdict(sig: SignatureInfo): SignatureVerdict {
  const failure = sig.status_detail ? [sig.status_detail] : [];
  switch (sig.status) {
    case "valid":
      break;
    case "tampered":
      return {
        tone: "danger",
        message: msg("Belge imzalandıktan sonra değiştirilmiş. Bu imza artık geçerli değil."),
        details: failure,
      };
    case "invalid":
      return { tone: "danger", message: msg("İmza geçersiz. Bu imzaya güvenmeyin."), details: failure };
    default:
      return {
        tone: "unknown",
        message: msg("İmza doğrulanamadı; geçerli mi geçersiz mi olduğu bilinmiyor."),
        details: failure,
      };
  }

  const problem = chainProblem(sig);
  const also = problem ? [problem.also] : [];
  if (sig.weak_digest) {
    return {
      tone: "caution",
      message: msg(
        "İmza belgeyle eşleşiyor, ancak artık güvenli sayılmayan eski bir yöntem (SHA-1 veya daha eskisi) kullanılmış. Belgenin değişmediği kesin olarak söylenemez."
      ),
      details: also,
    };
  }
  if (!sig.covers_whole_document) {
    return {
      tone: "caution",
      message: msg("İmza geçerli, ancak imzadan sonra belgeye ekleme yapılmış. İmza bu eklemeyi kapsamıyor."),
      details: [msg("Ekleme, sonradan atılan başka bir imza da olabilir."), ...also],
    };
  }
  if (problem) {
    return { tone: "caution", message: problem.message, details: problem.details };
  }
  return {
    tone: "trusted",
    message: msg("İmza geçerli: belge imzalandıktan sonra değişmemiş ve sertifika bu bilgisayarda güvenilir."),
    details: [],
  };
}

/** The most alarming tone among all signatures; green only if every one is. */
export function overallTone(signatures: SignatureInfo[]): SignatureTone {
  if (signatures.length === 0) return "unknown";
  return SEVERITY[Math.max(...signatures.map((s) => SEVERITY.indexOf(signatureVerdict(s).tone)))];
}

/** Show with `$t(toneLabel[tone])`. */
export const toneLabel: Record<SignatureTone, string> = {
  trusted: msg("Geçerli"),
  caution: msg("Dikkat"),
  unknown: msg("Doğrulanamadı"),
  danger: msg("Geçersiz"),
};

export const toneIcon = {
  trusted: ShieldCheck,
  caution: ShieldAlert,
  unknown: ShieldQuestionMark,
  danger: ShieldX,
};

/** Border, background and text colors for badges and banners. */
export const toneClass: Record<SignatureTone, string> = {
  trusted:
    "border-emerald-200 bg-emerald-50 text-emerald-700 dark:border-emerald-900/60 dark:bg-emerald-950/60 dark:text-emerald-300",
  caution:
    "border-amber-200 bg-amber-50 text-amber-800 dark:border-amber-900/60 dark:bg-amber-950/60 dark:text-amber-300",
  unknown: "border-zinc-300 bg-zinc-100 text-zinc-700 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
  danger: "border-rose-200 bg-rose-50 text-rose-700 dark:border-rose-900/60 dark:bg-rose-950/60 dark:text-rose-300",
};

/** Extra hover color for tones used on buttons. */
export const toneHoverClass: Record<SignatureTone, string> = {
  trusted: "hover:bg-emerald-100 dark:hover:bg-emerald-900/50",
  caution: "hover:bg-amber-100 dark:hover:bg-amber-900/50",
  unknown: "hover:bg-zinc-200 dark:hover:bg-zinc-700",
  danger: "hover:bg-rose-100 dark:hover:bg-rose-900/50",
};
