// ui/src/apps/catalog/dialogs/EnumEditorDialog.tsx

import { useState, useEffect } from "react";
import { useTranslation } from "react-i18next";
import { Plus, Trash2 } from "../../../components/icons";
import { iconMd } from "../../../styles/spacing";
import Dialog, { DialogBody, DialogFooter } from "../../../components/Dialog";
import { Input, SecondaryButton, PrimaryButton } from "../../../components/forms";
import { helpText, labelSmall } from "../../../styles";
import { parseIntValue, isValidIntValue } from "../../../utils/numberUtils";
import { Button, IconButton } from "../../../components/Button";
import { Alert } from "../../../components/Alert";

export type EnumValue = {
  rawValue: string;
  label: string;
};

export type EnumEditorDialogProps = {
  open: boolean;
  enumValues: Record<string, string>;
  onSave: (values: Record<string, string>) => void;
  onCancel: () => void;
};

function recordToArray(record: Record<string, string>): EnumValue[] {
  return Object.entries(record).map(([rawValue, label]) => ({ rawValue, label }));
}

function arrayToRecord(arr: EnumValue[]): Record<string, string> {
  const result: Record<string, string> = {};
  for (const { rawValue, label } of arr) {
    if (rawValue.trim() !== "") {
      // Convert hex values to decimal integers for storage
      const numValue = parseIntValue(rawValue);
      result[numValue.toString()] = label;
    }
  }
  return result;
}

export default function EnumEditorDialog({
  open,
  enumValues,
  onSave,
  onCancel,
}: EnumEditorDialogProps) {
  const { t } = useTranslation("catalog");
  const [values, setValues] = useState<EnumValue[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      const arr = recordToArray(enumValues);
      // Sort by numeric key
      arr.sort((a, b) => {
        const numA = parseInt(a.rawValue, 10);
        const numB = parseInt(b.rawValue, 10);
        if (isNaN(numA) && isNaN(numB)) return 0;
        if (isNaN(numA)) return 1;
        if (isNaN(numB)) return -1;
        return numA - numB;
      });
      setValues(arr.length > 0 ? arr : [{ rawValue: "", label: "" }]);
      setError(null);
    }
  }, [open, enumValues]);

  const handleAdd = () => {
    setValues([...values, { rawValue: "", label: "" }]);
  };

  const handleRemove = (index: number) => {
    setValues(values.filter((_, i) => i !== index));
  };

  const handleChange = (index: number, field: "rawValue" | "label", value: string) => {
    const updated = [...values];
    updated[index] = { ...updated[index], [field]: value };
    setValues(updated);
    setError(null);
  };

  const validate = (): boolean => {
    // Filter out empty rows
    const nonEmpty = values.filter((v) => v.rawValue.trim() !== "" || v.label.trim() !== "");

    // Check for valid integer raw values (decimal or hex)
    for (const v of nonEmpty) {
      const trimmed = v.rawValue.trim();
      if (trimmed === "") {
        setError(t("enumDialog.rawEmpty"));
        return false;
      }
      if (!isValidIntValue(trimmed)) {
        setError(t("enumDialog.rawInvalid", { value: trimmed }));
        return false;
      }
      if (v.label.trim() === "") {
        const num = parseIntValue(trimmed);
        setError(t("enumDialog.labelEmpty", { value: num }));
        return false;
      }
    }

    // Check for duplicates (comparing as integers to catch 0x10 == 16)
    const seen = new Map<number, string>();
    for (const v of nonEmpty) {
      const num = parseIntValue(v.rawValue);
      if (seen.has(num)) {
        setError(t("enumDialog.duplicate", { value: v.rawValue.trim(), existing: seen.get(num) }));
        return false;
      }
      seen.set(num, v.rawValue.trim());
    }

    return true;
  };

  const handleSave = () => {
    if (!validate()) return;

    // Filter out empty rows and convert to record
    const nonEmpty = values.filter((v) => v.rawValue.trim() !== "" && v.label.trim() !== "");
    onSave(arrayToRecord(nonEmpty));
  };

  if (!open) return null;

  return (
    <Dialog isOpen={open} size="lg" onClose={onCancel} title={t("enumDialog.title")}>
      <DialogBody>
        <p className={`${helpText} mb-4`}>
          {t("enumDialog.description")}
        </p>

        <div className="space-y-2 max-h-80 overflow-y-auto">
          <div className={`grid grid-cols-[1fr_2fr_auto] gap-2 ${labelSmall} px-1`}>
            <span>{t("enumDialog.rawValue")}</span>
            <span>{t("enumDialog.label")}</span>
            <span className="w-8"></span>
          </div>

          {values.map((v, i) => (
            <div key={i} className="grid grid-cols-[1fr_2fr_auto] gap-2 items-center">
              <Input
                size="lg"
                type="text"
                value={v.rawValue}
                onChange={(e) => handleChange(i, "rawValue", e.target.value)}
                placeholder={t("enumDialog.rawPlaceholder")}
              />
              <Input
                size="lg"
                type="text"
                value={v.label}
                onChange={(e) => handleChange(i, "label", e.target.value)}
                placeholder={t("enumDialog.label")}
              />
              <IconButton
                onClick={() => handleRemove(i)}
                tone="danger"
                title={t("common:actions.remove")}
              >
                <Trash2 className={iconMd} />
              </IconButton>
            </div>
          ))}
        </div>

        <Button
          onClick={handleAdd}
          variant="ghost"
          tone="primary"
          size="lg"
          className="mt-3"
        >
          <Plus className={iconMd} />
          {t("enumDialog.addValue")}
        </Button>

        {error && (
          <Alert tone="danger" className="mt-4">{error}</Alert>
        )}
      </DialogBody>
      <DialogFooter>
        <SecondaryButton onClick={onCancel}>{t("common:actions.cancel")}</SecondaryButton>
        <PrimaryButton onClick={handleSave}>{t("common:actions.save")}</PrimaryButton>
      </DialogFooter>
    </Dialog>
  );
}
