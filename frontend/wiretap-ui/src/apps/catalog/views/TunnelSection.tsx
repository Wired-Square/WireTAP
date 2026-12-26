// ui/src/apps/catalog/views/TunnelSection.tsx

import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Pencil, Trash2 } from "../../../components/icons";
import { iconMd } from "../../../styles/spacing";
import { sectionHeaderText } from "../../../styles";
import type { Frame } from "../../../types/catalogModel";
import ConfirmDeleteDialog from "../../../dialogs/ConfirmDeleteDialog";
import { Button, IconButton } from "../../../components/Button";
import { byteToHex } from "../../../utils/byteUtils";
import { formatFrameId } from "../../../utils/frameIds";
import { NotesCard, PropertyCard } from "./PropertyCard";

export type TunnelSectionProps = {
  frame: Frame;
  displayFrameIdFormat?: "hex" | "decimal";
  onEditTunnel?: (key: string) => void;
  onRemoveTunnel?: (key: string) => void;
};

export default function TunnelSection({ frame, displayFrameIdFormat = "hex", onEditTunnel, onRemoveTunnel }: TunnelSectionProps) {
  const { t } = useTranslation("catalog");
  const [confirmRemove, setConfirmRemove] = useState(false);
  const { tunnel } = frame;
  const none = <span className="text-muted">{t("canFrameView.none")}</span>;
  const id = (value?: number | null) => (value == null ? none : formatFrameId(value, displayFrameIdFormat, frame.isExtended));
  const byte = (value: number) => `0x${byteToHex(value)}`;

  const cards = (): [string, ReactNode][] => {
    if (!tunnel) return [];
    if (tunnel.protocol === "modbusRtu")
      return [
        ["tunnel.deviceAddress", tunnel.deviceAddress ?? t("tunnel.anyAddress")],
        ["tunnel.vendorFunctions", tunnel.vendorFunctions?.length ? tunnel.vendorFunctions.map(byte).join(", ") : none],
        ["tunnel.allowBroadcast", t(tunnel.allowBroadcast ? "tunnel.yes" : "tunnel.no")],
      ];
    const isoTp: [string, ReactNode][] = [
      ["tunnel.peer", id(tunnel.peer)],
      ["tunnel.carries", t(`tunnel.payloads.${tunnel.carries ?? "raw"}`)],
      ["tunnel.node", tunnel.node ?? none],
      ["tunnel.addressing", t(`tunnel.addressings.${tunnel.addressing ?? "normal"}`)],
    ];
    if (tunnel.address != null)
      isoTp.push(["tunnel.address", byte(tunnel.address)], ["tunnel.peerAddress", byte(tunnel.peerAddress ?? tunnel.address)]);
    return [...isoTp, ["tunnel.functional", id(tunnel.functional)]];
  };

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between">
        <h3 className={sectionHeaderText}>
          {tunnel ? t("tunnel.headingOf", { protocol: t(`tunnel.protocols.${tunnel.protocol}`) }) : t("tunnel.heading")}
        </h3>
        <div className="flex items-center gap-2">
          {onEditTunnel && !tunnel && (
            <Button onClick={() => onEditTunnel(frame.key)} size="sm">
              {t("tunnel.add")}
            </Button>
          )}
          {onEditTunnel && tunnel && (
            <IconButton onClick={() => onEditTunnel(frame.key)} title={t("tunnel.edit")}>
              <Pencil className={`${iconMd} text-secondary`} />
            </IconButton>
          )}
          {onRemoveTunnel && tunnel && (
            <IconButton onClick={() => setConfirmRemove(true)} tone="danger" title={t("tunnel.remove")}>
              <Trash2 className={`${iconMd} text-danger`} />
            </IconButton>
          )}
        </div>
      </div>
      {tunnel && (
        <div className="grid grid-cols-2 gap-4">
          {cards().map(([label, value]) => (
            <PropertyCard key={label} label={t(label)}>
              {value}
            </PropertyCard>
          ))}
        </div>
      )}
      <NotesCard notes={tunnel?.notes} />
      {onRemoveTunnel && (
        <ConfirmDeleteDialog
          open={confirmRemove}
          title={t("tunnel.removeTitle")}
          messageKey="catalog:tunnel.removeMessage"
          name={frame.key}
          confirmText={t("common:actions.remove")}
          onCancel={() => setConfirmRemove(false)}
          onConfirm={() => {
            setConfirmRemove(false);
            onRemoveTunnel(frame.key);
          }}
        />
      )}
    </div>
  );
}
