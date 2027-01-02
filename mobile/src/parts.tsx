// The building blocks, as crates/yappr/src/ui/parts.rs has them.

import type { CSSProperties, ReactNode } from "react";
import { useBack } from "./back";
import calm from "../../assets/logo/face-calm.svg";
import upset from "../../assets/logo/face-upset.svg";
import laughing from "../../assets/logo/yappr.svg";

/** Letters of the font "Yappr Icons", see scripts/fonts.py. */
const ICONS = {
  mic: "\ue31d",
  history: "\ue8b3",
  settings: "\ue429",
  computer: "\uef5b",
  laptop: "\ue31e",
  phone: "\ue7ba",
  scan: "\uf206",
  copy: "\ue14d",
  delete: "\ue92e",
  retry: "\ue042",
  forward: "\ue5cc",
  down: "\ue313",
  back: "\ue5c4",
  close: "\ue5cd",
  check: "\ue668",
  keyboard: "\ue312",
  bubble: "\ue0cb",
};
export type IconName = keyof typeof ICONS;

export const Icon = ({
  name,
  size = 22,
}: {
  name: IconName;
  size?: number;
}) => (
  <span className="icon" style={{ fontSize: size }} aria-hidden>
    {ICONS[name]}
  </span>
);

const FACES = { calm, upset, laughing };

export const Face = ({
  which,
  size,
}: {
  which: keyof typeof FACES;
  size: number;
}) => (
  <img
    src={FACES[which]}
    width={size}
    height={size}
    alt=""
    style={{ flex: "none" }}
  />
);

export const Button = ({
  look = "soft",
  size = "large",
  icon,
  busy,
  children,
  ...rest
}: {
  look?: "main" | "soft" | "danger" | "plain";
  size?: "huge" | "large" | "small";
  icon?: IconName;
  busy?: boolean;
  children: ReactNode;
} & React.ButtonHTMLAttributes<HTMLButtonElement>) => (
  <button
    type="button"
    className={`button ${look} ${size}`}
    disabled={busy}
    {...rest}
  >
    {icon && <Icon name={icon} size={18} />}
    <span>{children}</span>
  </button>
);

export const Section = ({
  children,
  aside,
}: {
  children: ReactNode;
  aside?: ReactNode;
}) => (
  <div className="section">
    <h2>{children}</h2>
    {aside}
  </div>
);

export const Row = ({
  title,
  below,
  left,
  right,
  toggle,
  onClick,
}: {
  title: ReactNode;
  below?: ReactNode;
  left?: ReactNode;
  right?: ReactNode;
  /** Next to what can be tapped, because it does something else. */
  toggle?: ReactNode;
  onClick?: () => void;
}) => {
  const inside = (
    <>
      {left}
      <span className="lines">
        <span className="title">{title}</span>
        {below && <span className="below">{below}</span>}
      </span>
      {right}
    </>
  );
  if (toggle) {
    return (
      <div className="row two">
        <button type="button" onClick={onClick}>
          {inside}
        </button>
        {toggle}
      </div>
    );
  }
  return onClick ? (
    <button type="button" className="row" onClick={onClick}>
      {inside}
    </button>
  ) : (
    <div className="row">{inside}</div>
  );
};

export const Round = ({ name }: { name: IconName }) => (
  <span className="round">
    <Icon name={name} size={20} />
  </span>
);

export const Tag = ({
  tone,
  children,
}: {
  tone: "live" | "ring" | "danger";
  children: ReactNode;
}) => <span className={`tag ${tone}`}>{children}</span>;

export const Toggle = ({
  on,
  label,
  onChange,
}: {
  on: boolean;
  label: string;
  onChange: (on: boolean) => void;
}) => (
  <button
    type="button"
    role="switch"
    aria-checked={on}
    aria-label={label}
    className="toggle"
    onClick={() => onChange(!on)}
  >
    <span />
  </button>
);

/** One of a few. */
export const Choices = <T extends string>({
  label,
  all,
  chosen,
  onChoose,
}: {
  label: string;
  all: readonly (readonly [T, string])[];
  chosen: T;
  onChoose: (one: T) => void;
}) => (
  <div className="where few" role="radiogroup" aria-label={label}>
    {all.map(([value, name]) => (
      <button
        key={value}
        type="button"
        role="radio"
        aria-checked={value === chosen}
        onClick={() => onChoose(value)}
      >
        <span>{name}</span>
      </button>
    ))}
  </div>
);

/** Something to know right now. */
export const Card = ({
  title,
  children,
  action,
}: {
  title: string;
  children: ReactNode;
  action?: ReactNode;
}) => (
  <div className="card">
    <Face which="upset" size={40} />
    <span className="lines">
      <span className="title">{title}</span>
      <span className="below">{children}</span>
      {action}
    </span>
  </div>
);

export const Dialog = ({
  title,
  children,
  yes,
  look = "danger",
  busy,
  onYes,
  onNo,
}: {
  title: string;
  children: ReactNode;
  yes: string;
  look?: "main" | "danger";
  /** It can't be a yes yet. */
  busy?: boolean;
  onYes: () => void;
  onNo: () => void;
}) => {
  useBack(onNo);
  return (
    <div className="veil" onClick={onNo}>
      <div
        className="dialog"
        role="alertdialog"
        aria-label={title}
        onClick={(e) => e.stopPropagation()}
      >
        <h1>{title}</h1>
        {typeof children === "string" ? <p>{children}</p> : children}
        <div className="choices">
          <Button look="plain" onClick={onNo}>
            Cancel
          </Button>
          <Button look={look} busy={busy} onClick={onYes}>
            {yes}
          </Button>
        </div>
      </div>
    </div>
  );
};

export const Page = ({
  title,
  below,
  aside,
  onBack,
  children,
  style,
}: {
  title: string;
  below?: ReactNode;
  aside?: ReactNode;
  onBack?: () => void;
  children: ReactNode;
  style?: CSSProperties;
}) => {
  useBack(() => onBack?.(), onBack !== undefined);
  return (
    <main className="page" style={style}>
      <header>
        {onBack && (
          <button
            type="button"
            className="back"
            aria-label="Back"
            onClick={onBack}
          >
            <Icon name="back" size={24} />
          </button>
        )}
        <div>
          <h1>{title}</h1>
          {below && <p>{below}</p>}
        </div>
        {aside}
      </header>
      <div className="content">{children}</div>
    </main>
  );
};
