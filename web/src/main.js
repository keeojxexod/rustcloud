import { mount } from 'svelte';
import './lib/skins.css';
import App from './App.svelte';

const app = mount(App, {
  target: /** @type {HTMLElement} */ (document.getElementById('app')),
});

export default app;
