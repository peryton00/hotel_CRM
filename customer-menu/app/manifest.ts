import type { MetadataRoute } from 'next';

export default function manifest(): MetadataRoute.Manifest {
  return {
    name: 'Restaurant Menu & Dining Orders',
    short_name: 'Menu',
    description: 'View fresh dishes, customize options, and order directly from your table.',
    start_url: '/',
    display: 'standalone',
    orientation: 'portrait',
    background_color: '#f8f6f2',
    theme_color: '#c21807',
    icons: [
      {
        src: '/logo.svg',
        sizes: 'any',
        type: 'image/svg+xml',
      },
      {
        src: '/appicon.svg',
        sizes: 'any',
        type: 'image/svg+xml',
        purpose: 'maskable',
      },
    ],
  };
}
