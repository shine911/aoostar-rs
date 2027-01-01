import { mount } from 'svelte';
import App from './App.svelte';
import './app.css';
import { initLocale, translate } from './lib/i18n';

initLocale();
document.title = translate('header.title');

const app = mount(App, {
  target: document.getElementById('app')!,
});

export default app;
