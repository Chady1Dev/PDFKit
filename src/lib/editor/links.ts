import { msg, tr } from "../i18n";
import type { PdfLink } from "../pdf";
import { pushToast } from "../stores";

const messages = {
  jumped: (page: number) => tr("{page}. sayfaya gidildi", { page }),
  unsafeLink: msg("Güvenlik koruması: Güvenli olmayan bağlantı engellendi."),
  invalidLink: msg("Güvenlik koruması: Geçersiz veya güvenli olmayan bağlantı engellendi."),
  copiedLink: (host: string) => tr("Sıfır-Ağ Koruması: Harici bağlantı açılmadı, panoya kopyalandı ({host})", { host }),
};

/** Follows links inside the document. External ones are never opened, only copied to the clipboard. */
export function followLink(link: PdfLink, pageCount: number, goToPage: (page: number) => void) {
  if (link.destPage && link.destPage >= 1 && link.destPage <= pageCount) {
    goToPage(link.destPage);
    pushToast(messages.jumped(link.destPage), "info");
    return;
  }
  if (!link.url) return;
  try {
    const parsed = new URL(link.url);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      pushToast(messages.unsafeLink, "error");
      return;
    }
    navigator.clipboard?.writeText(parsed.href).catch(() => {});
    pushToast(messages.copiedLink(parsed.hostname), "info");
  } catch {
    pushToast(messages.invalidLink, "error");
  }
}
