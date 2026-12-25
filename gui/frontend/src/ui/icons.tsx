/* Uniform 1.45px-stroke SVG icon set + custom Rust-palette WinRAR-homage brand mark. */
export interface IconProps {
  size?: number;
  class?: string;
}

const s = (props: IconProps) => props.size ?? 15;

export function RsrarBrandMark(props: IconProps) {
  const sz = () => props.size ?? 44;
  return (
    <svg width={sz()} height={sz()} viewBox="0 0 64 64" fill="none" aria-hidden="true" class={props.class}>
      <rect x="4" y="4" width="56" height="56" rx="14" fill="#101014" stroke="#2C2C34" stroke-width="1.45" />
      <g transform="translate(1, 0.5)">
        <path d="M16 17h26l6-3H22l-6 3Z" fill="#D25638" />
        <path d="M42 17v10l6-3V14l-6 3Z" fill="#E8DFCE" stroke="#561A0E" stroke-width="1" />
        <rect x="14" y="17" width="28" height="10" rx="2.5" fill="#BC442A" />
        <path d="M42 29h6v-3l-6 3Z" fill="#EA7C44" />
        <path d="M42 29v10l6-3V26l-6 3Z" fill="#E8DFCE" stroke="#66260E" stroke-width="1" />
        <rect x="14" y="29" width="28" height="10" rx="2.5" fill="#D8642E" />
        <path d="M42 41v10l6-3V38l-6 3Z" fill="#E8DFCE" stroke="#703A10" stroke-width="1" />
        <rect x="14" y="41" width="28" height="10" rx="2.5" fill="#E48A38" />
        <rect x="18" y="17.5" width="1.5" height="9" fill="#F6DFA0" />
        <rect x="21" y="17.5" width="1.5" height="9" fill="#F6DFA0" />
        <rect x="18" y="29.5" width="1.5" height="9" fill="#F6DFA0" />
        <rect x="21" y="29.5" width="1.5" height="9" fill="#F6DFA0" />
        <rect x="18" y="41.5" width="1.5" height="9" fill="#FFF0C4" />
        <rect x="21" y="41.5" width="1.5" height="9" fill="#FFF0C4" />
        <rect x="27.5" y="16" width="6.5" height="36" rx="1.2" fill="#231E1C" />
        <rect x="26" y="30" width="9.5" height="8" rx="2" fill="#181617" stroke="#D8DCE4" stroke-width="1.8" />
        <line x1="30.75" y1="30" x2="30.75" y2="35" stroke="#ECEEF4" stroke-width="1.45" stroke-linecap="round" />
      </g>
    </svg>
  );
}

export function GithubIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      <path d="M8 0C3.58 0 0 3.58 0 8a8 8 0 0 0 5.47 7.59c.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82A7.65 7.65 0 0 1 8 3.84c.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  );
}

export function RefreshIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class={props.class}>
      <path d="M13.5 8a5.5 5.5 0 1 1-1.5-3.8" />
      <path d="M13.5 2.5v3h-3" />
    </svg>
  );
}

export function FolderIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="M2 4.2A1.2 1.2 0 0 1 3.2 3h2.9l1.4 1.6h5.3A1.2 1.2 0 0 1 14 5.8v6a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 11.8V4.2Z" />
    </svg>
  );
}

export function ArchiveIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <rect x="2" y="2.5" width="12" height="3" rx="1" />
      <path d="M3 5.5v7a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-7" />
      <path d="M6.5 8.5h3" stroke-linecap="round" />
    </svg>
  );
}

export function FileTextIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="M4 2h5.5L13 5.5V13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1Z" />
      <path d="M9.5 2v3.5H13M5.5 8.5h5M5.5 11h3.5" stroke-linecap="round" />
    </svg>
  );
}

export function FileCodeIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M5.5 4.5 2.5 8l3 3.5M10.5 4.5l3 3.5-3 3.5M9 3.5l-2 9" />
    </svg>
  );
}

export function FileImageIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
      <circle cx="5.8" cy="6" r="1.1" />
      <path d="m2.5 11.5 3.3-3 2.7 2.4 2.2-1.9 2.8 2.5" stroke-linecap="round" />
    </svg>
  );
}

export function LinkIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true">
      <path d="M6.7 9.3a2.6 2.6 0 0 0 3.7 0l2.1-2.1a2.6 2.6 0 0 0-3.7-3.7L7.6 4.7" />
      <path d="M9.3 6.7a2.6 2.6 0 0 0-3.7 0L3.5 8.8a2.6 2.6 0 0 0 3.7 3.7l1.2-1.2" />
    </svg>
  );
}

export function LockIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <rect x="3.5" y="7" width="9" height="6.5" rx="1.2" />
      <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
    </svg>
  );
}

export function ShieldAlertIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="M8 1.8 13 4v4.1c0 3-2.1 5.1-5 6.1-2.9-1-5-3.1-5-6.1V4l5-2.2Z" />
      <path d="M8 5.5v3M8 10.7h.01" stroke-linecap="round" />
    </svg>
  );
}

export function CheckShieldIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M8 1.8 13 4v4.1c0 3-2.1 5.1-5 6.1-2.9-1-5-3.1-5-6.1V4l5-2.2Z" />
      <path d="m5.8 8.2 1.5 1.5 3.1-3.2" />
    </svg>
  );
}

export function ExtractIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M8 2.5v7.5m0 0-3-3m3 3 3-3M2.5 12.5h11" />
    </svg>
  );
}

export function FolderInputIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M2 5V4.2A1.2 1.2 0 0 1 3.2 3h2.9l1.4 1.6h5.3A1.2 1.2 0 0 1 14 5.8v6a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 11.8V10.5" />
      <path d="M1.5 8h6.5m0 0L6 6m2 2-2 2" />
    </svg>
  );
}

export function PlusIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
      <path d="M8 3v10M3 8h10" />
    </svg>
  );
}

export function EyeIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="M1.5 8s2.6-4.2 6.5-4.2S14.5 8 14.5 8s-2.6 4.2-6.5 4.2S1.5 8 1.5 8Z" />
      <circle cx="8" cy="8" r="1.8" />
    </svg>
  );
}

export function EditExternalIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M10.8 2.5 13.5 5.2 6.2 12.5H3.5V9.8l7.3-7.3Z" />
    </svg>
  );
}

export function SearchIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true">
      <circle cx="7" cy="7" r="4.3" />
      <path d="m10.3 10.3 3.2 3.2" />
    </svg>
  );
}

export function WrenchIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M10.2 2.4a3.2 3.2 0 0 0-3 4.3L2.8 11.1a1.4 1.4 0 0 0 2 2l4.4-4.4a3.2 3.2 0 0 0 4.3-3l-2 2-1.8-1.8 2-2a3.2 3.2 0 0 0-1.5-1.5Z" />
    </svg>
  );
}

export function CloudIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="M4.5 12h7.3a2.7 2.7 0 0 0 .4-5.4 4 4 0 0 0-7.7-.8A2.8 2.8 0 0 0 4.5 12Z" />
    </svg>
  );
}

export function KeyIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="5.5" cy="8.5" r="3" />
      <path d="M7.7 6.3 13 2l.8 2-1.7 1.3.9 1.1" />
    </svg>
  );
}

export function LayersIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="m8 2.2 5.8 3L8 8.2l-5.8-3L8 2.2Z" />
      <path d="m2.2 8 5.8 3 5.8-3M2.2 10.8 8 13.8l5.8-3" stroke-linecap="round" />
    </svg>
  );
}

export function GitCompareIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="4" cy="3.8" r="1.5" />
      <circle cx="12" cy="12.2" r="1.5" />
      <path d="M4 5.3v5.4a1.5 1.5 0 0 0 1.5 1.5H8m4-1.5V5.3A1.5 1.5 0 0 0 10.5 3.8H8" />
    </svg>
  );
}

export function SidebarIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
      <path d="M6 2.5v11" />
    </svg>
  );
}

export function InspectorIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
      <path d="M10 2.5v11" />
    </svg>
  );
}

export function QueueIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true">
      <path d="M2.5 4h11M2.5 8h8M2.5 12h5.5M11.5 10.5l1.5 1.5 2-2.5" />
    </svg>
  );
}

export function ChevronRightIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="m6 3.5 4.5 4.5L6 12.5" />
    </svg>
  );
}

export function ChevronDownIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="m3.5 6 4.5 4.5L12.5 6" />
    </svg>
  );
}

export function ArrowUpIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M8 13V3.5m0 0-3.5 3.5M8 3.5l3.5 3.5" />
    </svg>
  );
}

export function ArrowLeftIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M13 8H3.5m0 0L7 4.5M3.5 8 7 11.5" />
    </svg>
  );
}

export function ArrowRightIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M3 8h9.5m0 0L9 4.5M12.5 8 9 11.5" />
    </svg>
  );
}

export function PlayIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      <path d="M4.5 3.2v9.6L12.5 8 4.5 3.2Z" />
    </svg>
  );
}

export function PauseIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      <rect x="4" y="3" width="2.8" height="10" rx="0.8" />
      <rect x="9.2" y="3" width="2.8" height="10" rx="0.8" />
    </svg>
  );
}

export function XIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
      <path d="M4 4l8 8M12 4l-8 8" />
    </svg>
  );
}

export function SunIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true">
      <circle cx="8" cy="8" r="2.8" />
      <path d="M8 1.8v1.4M8 12.8v1.4M1.8 8h1.4M12.8 8h1.4M3.6 3.6l1 1M11.4 11.4l1 1M12.4 3.6l-1 1M4.6 11.4l-1 1" />
    </svg>
  );
}

export function MoonIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <path d="M12.8 9.8A5.2 5.2 0 0 1 6.2 3.2a5.4 5.4 0 1 0 6.6 6.6Z" />
    </svg>
  );
}

export function CopyIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round" aria-hidden="true">
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.2" />
      <path d="M10.5 5.5V3.7a1.2 1.2 0 0 0-1.2-1.2H3.7a1.2 1.2 0 0 0-1.2 1.2v5.6a1.2 1.2 0 0 0 1.2 1.2h1.8" />
    </svg>
  );
}

export function SlidersIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true">
      <path d="M2.5 4h11M2.5 8h11M2.5 12h11" />
      <circle cx="5.5" cy="4" r="1.4" fill="var(--bg-elevated)" />
      <circle cx="10.5" cy="8" r="1.4" fill="var(--bg-elevated)" />
      <circle cx="6.5" cy="12" r="1.4" fill="var(--bg-elevated)" />
    </svg>
  );
}

export function MaximizeIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M9.5 2.5h4v4M13.5 2.5 9 7M6.5 13.5h-4v-4M2.5 13.5 7 9" />
    </svg>
  );
}

export function TerminalIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class={props.class}>
      <path d="m3 4.5 3.5 3.5L3 11.5M8 11.5h5" />
    </svg>
  );
}

export function FolderOpenIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class={props.class}>
      <path d="M2 11.6V4.2A1.2 1.2 0 0 1 3.2 3h2.6l1.3 1.5h4.7A1.2 1.2 0 0 1 13 5.7V7" />
      <path d="M2.2 12.2 3.8 7.8A1 1 0 0 1 4.74 7h8.7a.8.8 0 0 1 .75 1.08l-1.5 4a1 1 0 0 1-.94.66H3.2a1 1 0 0 1-1-.54Z" />
    </svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <svg width={s(props)} height={s(props)} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class={props.class}>
      <path d="M3.2 8.4 6.5 11.6 12.8 4.8" />
    </svg>
  );
}
