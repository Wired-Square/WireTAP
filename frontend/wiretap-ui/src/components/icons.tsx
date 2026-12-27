// ui/src/components/icons.tsx

import type { ReactNode, RefAttributes, SVGProps } from "react";
import {
  VIEW_BOX,
  alert,
  arrowDown,
  arrowLeft,
  arrowRight,
  arrowUp,
  bang,
  binary,
  bolt,
  book,
  bookmark,
  branch,
  broadcast,
  bulb,
  bust,
  busts,
  cable,
  calculator,
  check,
  checkCircle,
  chevronDown,
  chevronLeft,
  chevronRight,
  chevronUp,
  chip,
  clock,
  cloudDownload,
  cloudUpload,
  cog,
  compare,
  copy,
  copyPlus,
  dashedCircle,
  database,
  download,
  exit,
  eye,
  eyeStruck,
  fan,
  flag,
  flask,
  floppy,
  folderOpen,
  funnel,
  gauge,
  glasses,
  globe,
  hash,
  history,
  info,
  layers,
  link,
  listNumbered,
  lock,
  magnifier,
  mapMarker,
  merge,
  minus,
  moon,
  more,
  network,
  page,
  pause,
  pencil,
  pin,
  pinStruck,
  play,
  plug,
  plus,
  pulse,
  refresh,
  send,
  server,
  shield,
  shieldBang,
  shieldCheck,
  shuffle,
  speaker,
  spinner,
  star,
  stethoscope,
  stop,
  sun,
  terminal,
  text,
  toggleOff,
  toggleOn,
  trash,
  undo,
  unlock,
  unplug,
  upload,
  wireless,
  x,
  xCircle,
} from "@wired-square/icons/bodies";

type GlyphProps = Omit<SVGProps<SVGSVGElement>, "ref" | "children" | "dangerouslySetInnerHTML"> &
  RefAttributes<SVGSVGElement> & { size?: number | string };

export type Glyph = (props: GlyphProps) => ReactNode;

const isLabelled = (props: object) =>
  Object.keys(props).some((name) => name.startsWith("aria-") || name === "role" || name === "title");

const drawn = new Map<string, Glyph>();

/** One component per drawing, so two names for the same picture compare equal. */
function glyph(body: string): Glyph {
  const known = drawn.get(body);
  if (known) return known;
  const markup = { __html: body };
  const Drawn: Glyph = ({ size = 24, strokeWidth = 2, ...rest }) => (
    <svg
      viewBox={VIEW_BOX}
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden={isLabelled(rest) ? undefined : true}
      {...rest}
      dangerouslySetInnerHTML={markup}
    />
  );
  drawn.set(body, Drawn);
  return Drawn;
}

export const Activity = glyph(pulse);
export const AlertCircle = glyph(bang);
export const AlertTriangle = glyph(alert);
export const ArrowDown = glyph(arrowDown);
export const ArrowLeft = glyph(arrowLeft);
export const ArrowRight = glyph(arrowRight);
export const ArrowUp = glyph(arrowUp);
export const Binary = glyph(binary);
export const BookOpen = glyph(book);
export const Bookmark = glyph(bookmark);
export const Cable = glyph(cable);
export const Calculator = glyph(calculator);
export const Check = glyph(check);
export const CheckCircle = glyph(checkCircle);
export const CheckCircle2 = glyph(checkCircle);
export const ChevronDown = glyph(chevronDown);
export const ChevronLeft = glyph(chevronLeft);
export const ChevronRight = glyph(chevronRight);
export const ChevronUp = glyph(chevronUp);
export const CircleCheck = glyph(checkCircle);
export const CircleDashed = glyph(dashedCircle);
export const CircleX = glyph(xCircle);
export const Clock = glyph(clock);
export const CloudDownload = glyph(cloudDownload);
export const CloudUpload = glyph(cloudUpload);
export const Cog = glyph(cog);
export const Copy = glyph(copy);
export const CopyPlus = glyph(copyPlus);
export const Cpu = glyph(chip);
export const Database = glyph(database);
export const Download = glyph(download);
export const Edit2 = glyph(pencil);
export const EllipsisVertical = glyph(more);
export const Eye = glyph(eye);
export const EyeOff = glyph(eyeStruck);
export const Fan = glyph(fan);
export const FileText = glyph(page);
export const Filter = glyph(funnel);
export const Flag = glyph(flag);
export const FlaskConical = glyph(flask);
export const FolderOpen = glyph(folderOpen);
export const Gauge = glyph(gauge);
export const GitBranch = glyph(branch);
export const GitCompare = glyph(compare);
export const GitMerge = glyph(merge);
export const Glasses = glyph(glasses);
export const Globe = glyph(globe);
export const Hash = glyph(hash);
export const History = glyph(history);
export const Info = glyph(info);
export const Layers = glyph(layers);
export const Lightbulb = glyph(bulb);
export const Link = glyph(link);
export const ListOrdered = glyph(listNumbered);
export const Loader = glyph(spinner);
export const Loader2 = glyph(spinner);
export const LoaderCircle = glyph(spinner);
export const Lock = glyph(lock);
export const LogOut = glyph(exit);
export const MapPin = glyph(mapMarker);
export const Minus = glyph(minus);
export const Moon = glyph(moon);
export const Network = glyph(network);
export const Pause = glyph(pause);
export const Pencil = glyph(pencil);
export const Pin = glyph(pin);
export const PinOff = glyph(pinStruck);
export const Play = glyph(play);
export const Plug = glyph(plug);
export const Plus = glyph(plus);
export const Radio = glyph(broadcast);
export const RefreshCcw = glyph(refresh);
export const RefreshCw = glyph(refresh);
export const RotateCcw = glyph(undo);
export const Save = glyph(floppy);
export const Search = glyph(magnifier);
export const Send = glyph(send);
export const Server = glyph(server);
export const Settings = glyph(cog);
export const Shield = glyph(shield);
export const ShieldAlert = glyph(shieldBang);
export const ShieldCheck = glyph(shieldCheck);
export const Shuffle = glyph(shuffle);
export const Square = glyph(stop);
export const Star = glyph(star);
export const Stethoscope = glyph(stethoscope);
export const Sun = glyph(sun);
export const Terminal = glyph(terminal);
export const ToggleLeft = glyph(toggleOff);
export const ToggleRight = glyph(toggleOn);
export const Trash2 = glyph(trash);
export const TriangleAlert = glyph(alert);
export const Type = glyph(text);
export const Unlock = glyph(unlock);
export const Unplug = glyph(unplug);
export const Upload = glyph(upload);
export const UploadCloud = glyph(cloudUpload);
export const User = glyph(bust);
export const Users = glyph(busts);
export const Volume2 = glyph(speaker);
export const Wifi = glyph(wireless);
export const X = glyph(x);
export const XCircle = glyph(xCircle);
export const Zap = glyph(bolt);

export {
  AppWindow,
  Archive,
  ArrowDownToLine,
  ArrowLeftRight,
  ArrowRightLeft,
  ArrowUpCircle,
  ArrowUpDown,
  BarChart2,
  BarChart3,
  Battery,
  BatteryCharging,
  BatteryFull,
  BatteryLow,
  BatteryWarning,
  Bell,
  BellOff,
  Bluetooth,
  Bot,
  Bus,
  Car,
  CarFront,
  CheckCheck,
  CheckSquare,
  ChevronsLeft,
  ChevronsRight,
  ChevronsUp,
  Circle,
  CircleDot,
  ClipboardCopy,
  ClipboardList,
  ClipboardPaste,
  CloudRain,
  Crosshair,
  DatabaseZap,
  Divide,
  DoorClosed,
  DoorOpen,
  Droplet,
  Droplets,
  FastForward,
  FileCode,
  FileDiff,
  FileDown,
  FilePlus,
  FileUp,
  FileX,
  Flame,
  FoldVertical,
  FolderGit2,
  Fuel,
  GitPullRequestArrow,
  Github,
  Grid3X3,
  GripVertical,
  HardDrive,
  HardDriveDownload,
  HardDriveUpload,
  HelpCircle,
  Image,
  Import,
  KeyRound,
  Layout,
  LayoutGrid,
  LifeBuoy,
  LightbulbOff,
  LineChart,
  Link2,
  List,
  ListChecks,
  ListFilter,
  ListPlus,
  ListX,
  Maximize2,
  Monitor,
  Palette,
  PanelLeft,
  PanelLeftClose,
  PenTool,
  PlayCircle,
  Power,
  PowerOff,
  Radar,
  Rewind,
  RotateCw,
  Ruler,
  ScanSearch,
  Settings2,
  Shapes,
  Signal,
  SkipBack,
  SkipForward,
  SlidersHorizontal,
  Snowflake,
  Sparkles,
  SquareSlash,
  StopCircle,
  Target,
  TextSelect,
  Thermometer,
  ThermometerSnowflake,
  ThermometerSun,
  Undo2,
  UnfoldVertical,
  Unlink,
  Usb,
  UserMinus,
  UserPlus,
  VolumeX,
  Wand2,
  Waves,
  WifiOff,
  Wind,
  Workflow,
  Wrench,
  ZapOff,
} from "lucide-react";
