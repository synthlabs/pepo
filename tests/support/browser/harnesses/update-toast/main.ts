import './native.svelte';
import { mount } from 'svelte';
import Harness from './harness.svelte';
import '../../../../../src/app.css';

mount(Harness, { target: document.body });
