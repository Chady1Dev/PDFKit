/** Reading state and position of AcroForm fields shown on top of a page. */
import type { PdfFormField } from "../pdf";

/** Values typed by the user, by field name. Fields that were not touched are absent. */
export type FormValues = Record<string, string>;

export interface FieldBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Field position in screen pixels. `rectPt` is in PDF points; `rect` is a fallback in page pixels. */
export function getFieldBox(field: PdfFormField, scale: number): FieldBox {
  const hasPoints = field.rectPt && field.rectPt.length === 4;
  const [x1, y1, x2, y2] = hasPoints ? field.rectPt : field.rect;
  const k = hasPoints ? scale : 1;
  return {
    left: x1 * k,
    top: y1 * k,
    width: Math.max(1, (x2 - x1) * k),
    height: Math.max(1, (y2 - y1) * k),
  };
}

export function fieldValue(field: PdfFormField, values: FormValues): string {
  return values[field.name] !== undefined ? values[field.name] : field.value;
}

const OFF_VALUES = ["", "off", "false", "0", "/"];

const normalize = (value: unknown) => String(value || "").trim().toLowerCase();

export function isCheckboxChecked(field: PdfFormField, values: FormValues): boolean {
  const value = normalize(fieldValue(field, values));
  if (OFF_VALUES.includes(value)) return false;
  if (field.buttonValue) return value === normalize(field.buttonValue) || value === "yes" || value === "on";
  return true;
}

export function isRadioChecked(field: PdfFormField, values: FormValues): boolean {
  const buttonValue = normalize(field.buttonValue);
  return buttonValue !== "" && normalize(fieldValue(field, values)) === buttonValue;
}
