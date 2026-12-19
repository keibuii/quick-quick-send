import { useId, type ReactNode } from 'react';

import { Icon, type IconName } from './Icon';

interface ButtonProps {
  icon?: IconName;
  children: ReactNode;
  onClick?: () => void;
  /** The less likely choice on a screen. */
  quiet?: boolean;
  disabled?: boolean;
  submit?: boolean;
}

export function Button({ icon, children, onClick, quiet, disabled, submit }: ButtonProps) {
  return (
    <button
      type={submit === true ? 'submit' : 'button'}
      className={quiet === true ? 'button quiet' : 'button'}
      disabled={disabled}
      onClick={onClick}
    >
      {icon !== undefined && <Icon name={icon} />}
      {children}
    </button>
  );
}

interface IconButtonProps {
  icon: IconName;
  label: string;
  onClick: () => void;
  /** The thing to do next, rather than one of several options. */
  primary?: boolean;
  disabled?: boolean;
}

export function IconButton({ icon, label, onClick, primary, disabled }: IconButtonProps) {
  return (
    <button
      type="button"
      className={primary === true ? 'icon-button primary' : 'icon-button'}
      disabled={disabled}
      aria-label={label}
      title={label}
      onClick={onClick}
    >
      <Icon name={icon} />
    </button>
  );
}

interface SwitchRowProps {
  icon: IconName;
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

export function SwitchRow({ icon, label, checked, onChange }: SwitchRowProps) {
  const id = useId();
  return (
    <div className="row">
      <Icon name={icon} />
      <span className="grow" id={id}>
        {label}
      </span>
      <button
        type="button"
        role="switch"
        className="switch"
        aria-checked={checked}
        aria-labelledby={id}
        onClick={() => {
          onChange(!checked);
        }}
      />
    </div>
  );
}

interface LinkRowProps {
  icon: IconName;
  label: string;
  value?: string;
  onClick: () => void;
}

/** A row that opens another screen. */
export function LinkRow({ icon, label, value, onClick }: LinkRowProps) {
  return (
    <button type="button" className="row link-row" onClick={onClick}>
      <Icon name={icon} />
      <span className="grow">{label}</span>
      {value !== undefined && <span className="soft">{value}</span>}
      <Icon name="next" />
    </button>
  );
}

interface TextFieldProps {
  icon?: IconName;
  label: string;
  value: string;
  placeholder?: string;
  maxLength?: number;
  onChange: (value: string) => void;
}

export function TextField({ icon, label, ...input }: TextFieldProps) {
  return (
    <label className="field">
      <span className="field-label">
        {icon !== undefined && <Icon name={icon} />}
        {label}
      </span>
      <input
        className="input"
        value={input.value}
        placeholder={input.placeholder}
        maxLength={input.maxLength}
        autoComplete="off"
        onChange={(event) => {
          input.onChange(event.target.value);
        }}
      />
    </label>
  );
}
