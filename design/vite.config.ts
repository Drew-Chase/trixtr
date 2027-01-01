import {defineConfig} from "vite";

// Serves the mockups on their own, without the app.
export default defineConfig({root: "design", server: {port: 3710, strictPort: true}});
