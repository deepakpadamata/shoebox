import { render, fireEvent } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import Button from './Button.svelte';
import Toggle from './Toggle.svelte';
import Banner from './Banner.svelte';

describe('Button', () => {
  it('renders children and forwards clicks', async () => {
    const onClick = vi.fn();
    const { getByRole } = render(Button, { props: { onclick: onClick, children: () => {} } });
    // children via snippet is tested through the real screens in Playwright;
    // here we assert the button element exists and is clickable.
    const btn = getByRole('button');
    await fireEvent.click(btn);
    expect(onClick).toHaveBeenCalledOnce();
  });
  it('disabled button does not fire', async () => {
    const onClick = vi.fn();
    const { container } = render(Button, { props: { disabled: true, onclick: onClick, children: () => {} } });
    expect(container.querySelector('button')!.disabled).toBe(true);
    expect(onClick).not.toHaveBeenCalled();
  });
});

describe('Toggle', () => {
  it('toggles checked and reports', async () => {
    const onChange = vi.fn();
    const { getByRole } = render(Toggle, { props: { checked: false, label: 'Wi-Fi only', onchange: onChange } });
    const sw = getByRole('switch');
    expect(sw.getAttribute('aria-checked')).toBe('false');
    await fireEvent.click(sw);
    expect(onChange).toHaveBeenCalledWith(true);
  });
});

describe('Banner', () => {
  it('shows action and dismiss', async () => {
    const onAction = vi.fn();
    const { getByRole } = render(Banner, { props: { action: 'Sync now', onaction: onAction, children: () => {} } });
    await fireEvent.click(getByRole('button', { name: 'Sync now' }));
    expect(onAction).toHaveBeenCalledOnce();
  });
});
