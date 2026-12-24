import { mount } from 'svelte';
import './lib/skins.css';
import App from './App.svelte';
import PublicShareView from './components/PublicShareView.svelte';

const shareMatch = window.location.pathname.match(/^\/s\/([^/]+)\/?/);

const app = shareMatch
  ? mount(PublicShareView, {
      target: /** @type {HTMLElement} */ (document.getElementById('app')),
      props: { token: decodeURIComponent(shareMatch[1]) },
    })
  : mount(App, {
      target: /** @type {HTMLElement} */ (document.getElementById('app')),
    });

export default app;
