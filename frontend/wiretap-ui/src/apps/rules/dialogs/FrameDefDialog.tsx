// Copyright 2026 Wired Square Pty Ltd

import { isCanInterface } from "../../../api/framelinkAxes";
import { IFACE_CAN, IFACE_HOST } from "../../../generated/framelinkNames";
import { useState, useEffect } from "react";
import { useTranslation } from "react-i18next";
import Dialog, { DialogBody, DialogFooter } from "../../../components/Dialog";
import { labelDefault } from "../../../styles/typography";
import { textSecondary } from "../../../styles";
import type { FrameHeader } from "../utils/bitGrid";
import { useNextIdField } from "../hooks/useFrameLinkAnswers";
import { formatHexId } from "../utils/formatHex";
import { SecondaryButton, PrimaryButton, Input, Select, Checkbox } from "../../../components/forms";
import { Alert } from "../../../components/Alert";
interface FrameDefDialogProps {
  isOpen: boolean;
  onClose: () => void;
  onSubmit: (headerInfo: {
    frameDefId: number;
    interfaceType: number;
    header: FrameHeader;
    payloadBytes: number;
    name?: string;
    description?: string;
  }) => void;
  interfaces: { index: number; iface_type: number; name: string }[];
  usedIds: Set<number>;
}

export default function FrameDefDialog({
  isOpen,
  onClose,
  onSubmit,
  interfaces,
  usedIds,
}: FrameDefDialogProps) {
  const { t } = useTranslation("rules");
  const [frameDefId, setFrameDefId] = useNextIdField(usedIds, "rule", isOpen);
  const [validationError, setValidationError] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");

  useEffect(() => {
    if (isOpen) {
      setName("");
      setDescription("");
    }
  }, [isOpen]);
  const frameInterfaces = interfaces.filter((i) => i.iface_type !== IFACE_HOST);
  const [interfaceType, setInterfaceType] = useState(
    frameInterfaces[0]?.iface_type ?? IFACE_CAN,
  );
  const [canId, setCanId] = useState("0");
  const [dlc, setDlc] = useState(8);
  const [extended, setExtended] = useState(false);
  const [payloadLength, setPayloadLength] = useState(64);

  const isCan = isCanInterface(interfaceType);

  const handleSubmit = () => {
    if (usedIds.has(frameDefId)) {
      setValidationError(t("frameDefDialog.errors.idInUse", { id: formatHexId(frameDefId) }));
      return;
    }
    setValidationError(null);
    if (isCan) {
      const canIdNum = parseInt(canId, 16);
      if (isNaN(canIdNum)) return;
    }
    const header: FrameHeader = isCan
      ? { type: "can", canId: parseInt(canId, 16) || 0, dlc, extended, flags: 0 }
      : { type: "serial", framingMode: 0 };
    onSubmit({
      frameDefId,
      interfaceType,
      header,
      payloadBytes: isCan ? dlc : payloadLength,
      name: name || undefined,
      description: description || undefined,
    });
    onClose();
  };

  return (
    <Dialog isOpen={isOpen} onClose={onClose} size="xl" title={t("frameDefDialog.title")}>
      <DialogBody>
        {validationError && (
          <Alert tone="danger" size="sm" className="mb-3">{validationError}</Alert>
        )}

        <div className="grid grid-cols-2 gap-4 mb-4">
          <div>
            <label className={labelDefault}>{t("frameDefDialog.fields.name")}</label>
            <Input
              size="lg"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("frameDefDialog.fields.namePlaceholder")}
            />
          </div>
          <div>
            <label className={labelDefault}>{t("frameDefDialog.fields.description")}</label>
            <Input
              size="lg"
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder={t("frameDefDialog.fields.namePlaceholder")}
            />
          </div>
        </div>

        <div className="grid grid-cols-2 gap-4 mb-4">
          <div>
            <label className={labelDefault}>{t("frameDefDialog.fields.frameDefId")}</label>
            <Input
              type="number"
              size="lg"
              value={frameDefId}
              onChange={(e) => setFrameDefId(parseInt(e.target.value) || 0)}
            />
          </div>
          <div>
            <label className={labelDefault}>{t("frameDefDialog.fields.interfaceType")}</label>
            <Select
              size="lg"
              value={interfaceType}
              onChange={(e) => setInterfaceType(parseInt(e.target.value))}
            >
              {frameInterfaces.map((iface) => (
                <option key={iface.index} value={iface.iface_type}>
                  {iface.name}
                </option>
              ))}
            </Select>
          </div>
        </div>

        {isCan && (
          <div className="grid grid-cols-3 gap-4 mb-4">
            <div>
              <label className={labelDefault}>{t("frameDefDialog.fields.canId")}</label>
              <Input
                type="text"
                size="lg"
                mono
                value={canId}
                onChange={(e) => setCanId(e.target.value)}
                placeholder={t("frameDefDialog.fields.canIdPlaceholder")}
              />
            </div>
            <div>
              <label className={labelDefault}>{t("frameDefDialog.fields.dlc")}</label>
              <Input
                type="number"
                size="lg"
                value={dlc}
                min={1}
                max={64}
                onChange={(e) => setDlc(parseInt(e.target.value) || 8)}
              />
            </div>
            <div className="flex items-end pb-2">
              <label className={`flex items-center gap-2 text-sm ${textSecondary}`}>
                <Checkbox
                  checked={extended}
                  onChange={(e) => setExtended(e.target.checked)}
                />
                {t("frameDefDialog.fields.extended")}
              </label>
            </div>
          </div>
        )}

        {!isCan && (
          <div className="grid grid-cols-2 gap-4 mb-4">
            <div>
              <label className={labelDefault}>{t("frameDefDialog.fields.payloadLength")}</label>
              <Input
                type="number"
                size="lg"
                value={payloadLength}
                min={1}
                max={512}
                onChange={(e) => setPayloadLength(Math.min(512, parseInt(e.target.value) || 64))}
              />
            </div>
          </div>
        )}
      </DialogBody>
      <DialogFooter>
        <SecondaryButton
          onClick={onClose}
        >
          {t("frameDefDialog.cancel")}
        </SecondaryButton>
        <PrimaryButton
          onClick={handleSubmit}
        >
          {t("frameDefDialog.submit")}
        </PrimaryButton>
      </DialogFooter>
    </Dialog>
  );
}
