import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { MantineProvider, createTheme } from '@mantine/core';
import '@mantine/core/styles.css';
import App from './App';
import './styles.css';

const theme = createTheme({
  primaryColor: 'gold',
  colors: {
    gold: ['#fbf5e8', '#f2e5c4', '#e9d49c', '#e0c375', '#d8b55a', '#c8a464', '#b08a43', '#8c6d33', '#685024', '#463515'],
    dark: ['#d8d0c4', '#b5ab9c', '#8f8576', '#6b6255', '#4a4238', '#38322b', '#2a2520', '#1f1b17', '#171411', '#0f0d0b'],
  },
  defaultRadius: 'md',
  fontFamily: 'system-ui, "Segoe UI", Roboto, sans-serif',
  headings: { fontWeight: '650' },
});

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <MantineProvider theme={theme} defaultColorScheme="dark">
      <App />
    </MantineProvider>
  </StrictMode>,
);
