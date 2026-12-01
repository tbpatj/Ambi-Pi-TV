<script lang="ts">
	import { type Snippet } from 'svelte';
	import Spinner from '../layout/loaders/Spinner.svelte';

	interface ButtonProps {
		children?: Snippet;
		icon?: string;
		disabled?: boolean;
		loading?: boolean;
		variant?: 'primary' | 'secondary' | 'danger' | 'ghost' | 'outline';
		size?: 'sm' | 'md' | 'lg';
		fullWidth?: boolean;
		onclick?: (e?: MouseEvent) => void;
		type?: 'button' | 'submit' | 'reset';
		class?: string;
		[key: string]: any;
	}

	let {
		children,
		icon,
		disabled = false,
		loading = false,
		variant = 'primary',
		size = 'md',
		fullWidth = true,
		onclick,
		type = 'button',
		class: customClass = '',
		...rest
	}: ButtonProps = $props();

	const variantClasses = {
		primary: 'bg-primary hover:bg-blue-600 text-white shadow-lg shadow-primary/20',
		secondary: 'bg-slate-800 hover:bg-slate-700 text-white',
		danger: 'bg-red-500/10 hover:bg-red-500/20 text-red-400',
		ghost: 'bg-transparent hover:bg-white/5 text-slate-300',
		outline: 'bg-transparent border border-slate-700 hover:bg-white/5 text-slate-300'
	};

	const sizeClasses = {
		sm: 'h-9 px-3 text-sm font-semibold',
		md: 'h-12 px-4 text-sm font-semibold',
		lg: 'h-14 px-6 text-base font-bold'
	};

	const baseClasses =
		'flex items-center justify-center gap-2 rounded-xl transition-all duration-200 active:scale-[0.98] cursor-pointer disabled:cursor-not-allowed disabled:opacity-60';

	const disabledHoverClasses = {
		primary: 'disabled:hover:bg-primary',
		secondary: 'disabled:hover:bg-slate-800',
		danger: 'disabled:hover:bg-red-500/10',
		ghost: 'disabled:hover:bg-transparent',
		outline: 'disabled:hover:bg-transparent'
	};

	const widthClass = fullWidth ? 'w-full' : '';

	const buttonClasses = `${baseClasses} ${disabledHoverClasses[variant]} ${variantClasses[variant]} ${sizeClasses[size]} ${widthClass} ${customClass}`;
</script>

<button {type} disabled={disabled || loading} {onclick} class={buttonClasses} {...rest}>
	{#if loading}
		<Spinner
			color={variant === 'primary' ? 'white' : 'primary'}
			width="20px"
			height="20px"
			lineWidth="2px"
		/>
	{:else if icon}
		<span class="material-symbols-outlined text-[18px]! leading-none">{icon}</span>
	{/if}
	{@render children?.()}
</button>

<style>
</style>
