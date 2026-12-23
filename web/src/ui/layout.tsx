import { useEffect, useRef, type CSSProperties, type ReactNode } from 'react';

import { IconButton } from './controls';
import { Icon, type IconName } from './Icon';
import { Logo } from './Logo';

interface HeaderProps {
  title: ReactNode;
  back?: { label: string; onClick: () => void };
  /** Shows the app's logo before the title. */
  logo?: boolean;
  /** Icon buttons on the right. */
  children?: ReactNode;
}

export function Header({ title, back, logo, children }: HeaderProps) {
  return (
    <header className="header">
      {back !== undefined && <IconButton icon="back" {...back} />}
      {logo === true && <Logo />}
      <h1>{title}</h1>
      {children}
    </header>
  );
}

/** Pushes what follows to the bottom, within reach of the thumb. */
export function Spacer() {
  return <div className="spacer" />;
}

interface MessageProps {
  icon: IconName;
  title: string;
  children?: ReactNode;
  warning?: boolean;
}

/** One icon, one sentence and what it means, centred in the free space. */
export function Message({ icon, title, children, warning }: MessageProps) {
  return (
    <div className="message">
      <div className={warning === true ? 'badge warning' : 'badge'}>
        <Icon name={icon} />
      </div>
      <h2>{title}</h2>
      {children !== undefined && <div className="soft">{children}</div>}
    </div>
  );
}

interface NoteProps {
  icon: IconName;
  children: ReactNode;
}

/** Something to know right now; read aloud when it appears. */
export function Note({ icon, children }: NoteProps) {
  return (
    <div className="note" role="status">
      <Icon name={icon} />
      <span>{children}</span>
    </div>
  );
}

interface RingProps {
  /** 0–100. */
  percent: number;
  color?: string;
  className: string;
  children: ReactNode;
}

export function Ring({ percent, color, className, children }: RingProps) {
  const style = { '--percent': `${String(percent)}%`, '--ring': color } as CSSProperties;
  return (
    <div className={`ring ${className}`} style={style}>
      {children}
    </div>
  );
}

interface SheetProps {
  label: string;
  onClose: () => void;
  /** Covers the screen of a phone. */
  full?: boolean;
  children: ReactNode;
}

/** A panel over the current screen; Escape or a tap outside closes it. */
export function Sheet({ label, onClose, full, children }: SheetProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => {
      element?.close();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      className={full === true ? 'sheet full' : 'sheet'}
      aria-label={label}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="sheet-body">{children}</div>
    </dialog>
  );
}

interface FactProps {
  icon: IconName;
  label: string;
  children: ReactNode;
}

/** A figure that its icon explains. */
export function Fact({ icon, label, children }: FactProps) {
  return (
    <span className="fact">
      <Icon name={icon} label={label} />
      {children}
    </span>
  );
}
