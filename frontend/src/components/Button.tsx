// new-look-calm-pass (A2): the one button. Three styles, two sizes; the classes live in styles/modern.css (.kw-button).
//   primary  the one main action in a view
//   quiet    everything else (edge adds a hairline, for a button that sits on a busy surface)
//   danger   delete / stop / remove: bad text on the soft bad fill
import { forwardRef, type ButtonHTMLAttributes } from 'react';

export type ButtonVariant = 'primary' | 'quiet' | 'danger';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: 'md' | 'sm';
  /** A hairline around a quiet button. */
  edge?: boolean;
  /** Square, icon only: give it an aria-label. */
  icon?: boolean;
}

export function buttonClass({ variant = 'quiet', size = 'md', edge = false, icon = false }: Pick<ButtonProps, 'variant' | 'size' | 'edge' | 'icon'> = {}): string {
  return ['kw-button', `kw-button-${variant}`, edge && 'kw-button-edge', size === 'sm' && 'kw-button-sm', icon && 'kw-button-icon'].filter(Boolean).join(' ');
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button({ variant, size, edge, icon, className, type = 'button', ...rest }, ref) {
  const cls = buttonClass({ variant, size, edge, icon });
  return <button ref={ref} type={type} className={className ? `${cls} ${className}` : cls} {...rest} />;
});
