import { mount } from 'svelte';
import Route from '../../../../../src/routes/+page.svelte';
import '../../../../../src/app.css';

mount(Route, { target: document.body });
