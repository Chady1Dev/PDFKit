// "Save the selected pages as one new PDF", shared by Organize and Split.
import { save } from "@tauri-apps/plugin-dialog";
import { baseName, organizePdf, type OrganizePage } from "./api";
import { logActivity } from "./activityStore";
import { pushToast } from "./stores";
import { errorText, msg, tr } from "./i18n";

const normalized = (path: string) => path.replace(/^\\\\\?\\/, "").replaceAll("/", "\\").toLowerCase();

/** Whether two Windows paths name the same file. */
export const isSamePath = (a: string, b: string): boolean => normalized(a) === normalized(b);

/** Asks where to save the pages. Null if cancelled or if the answer is the open document itself. */
export async function askExtractTarget(input: string): Promise<string | null> {
  const stem = baseName(input).replace(/\.pdf$/i, "");
  const output = await save({
    filters: [{ name: "PDF", extensions: ["pdf"] }],
    defaultPath: tr("{stem}_secilen_sayfalar.pdf", { stem }),
  });
  if (output && isSamePath(output, input)) {
    // The pages that were not selected would be lost.
    pushToast(tr("Seçilen sayfalar açık belgenin üzerine kaydedilemez. Farklı bir dosya adı seçin."), "error");
    return null;
  }
  return output;
}

/** Writes the pages in the given order and reports the result. */
export async function extractPages(input: string, pages: OrganizePage[], output: string): Promise<void> {
  try {
    const result = await organizePdf(input, pages, output);
    logActivity([baseName(input)], msg("Sayfalar Ayrıldı (Tek PDF)"), output);
    pushToast(tr("{n} sayfa içeren PDF başarıyla kaydedildi: {name}", { n: result.total_pages, name: baseName(output) }), "success", {
      label: tr("Klasöre Git"),
      path: output,
    });
  } catch (e) {
    pushToast(tr("Hata: {error}", { error: errorText(e) }), "error");
  }
}
