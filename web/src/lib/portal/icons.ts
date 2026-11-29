import type { Component } from 'svelte';
import {
	Calendar, FileText, HardDrive, KeyRound, Laptop, LifeBuoy, LockKeyhole, Mail, Monitor, Package, Phone, Printer, Receipt, Server,
	ShieldCheck, Smartphone, UserMinus, UserPlus, Users, Wifi
} from '@lucide/svelte';

/** The icons a request form can have in the portal's catalog (`request_forms.icon`). */
export const requestIcons: Record<string, Component<{ class?: string }>> = {
	'life-buoy': LifeBuoy,
	laptop: Laptop,
	monitor: Monitor,
	printer: Printer,
	smartphone: Smartphone,
	'hard-drive': HardDrive,
	server: Server,
	wifi: Wifi,
	mail: Mail,
	phone: Phone,
	'key-round': KeyRound,
	'lock-keyhole': LockKeyhole,
	'shield-check': ShieldCheck,
	'user-plus': UserPlus,
	'user-minus': UserMinus,
	users: Users,
	package: Package,
	'file-text': FileText,
	receipt: Receipt,
	calendar: Calendar
};

export const requestIcon = (name: string) => requestIcons[name] ?? LifeBuoy;
