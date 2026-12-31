// A stand-in for the brand kit and the templates, kept in memory: for tests and for `?mock`. NOT the real API: the logo is not looked at.

import { CloudError } from "../../bridge/cloudApi";
import { LOGO_TYPES, MOST_LOGO_BYTES, type BrandApi, type BrandKit, type SavedTemplate, type Templates } from "./api";

const LIMIT = 20;
const FONTS = ["Anton", "Montserrat", "Poppins"];

export function createMockBrand(): BrandApi {
  let kit: BrandKit = { colours: [], font: null, fonts: FONTS, logo: null };
  let templates: SavedTemplate[] = [];
  let serial = 0;
  const saved = async (change: Partial<BrandKit> = {}) => structuredClone((kit = { ...kit, ...change }));
  const all = async (): Promise<Templates> => structuredClone({ templates, limit: LIMIT });
  const found = (id: string) => {
    const template = templates.find((one) => one.id === id);
    if (!template) throw new CloudError(404, "not_found", "There is nothing here.");
    return template;
  };
  const only = (id: string) => (templates = templates.map((one) => ({ ...one, isDefault: one.id === id })));
  return {
    kit: () => saved(),
    save: (change) => saved(change),
    async setLogo(file) {
      if (!LOGO_TYPES.includes(file.type) || file.size > MOST_LOGO_BYTES) throw new CloudError(400, "bad_input", "That picture cannot be used.");
      return saved({ logo: { url: "/__files/logo", width: 64, height: 64 } });
    },
    removeLogo: () => saved({ logo: null }),
    templates: all,
    async createTemplate({ name, style, isDefault }) {
      if (!name.trim()) throw new CloudError(400, "bad_input", "Give the template a name of at most 40 characters.");
      if (templates.length >= LIMIT) throw new CloudError(409, "templates_full", `You can keep ${LIMIT} templates.`, "Delete one first.");
      const id = `tpl${++serial}`;
      templates.push({ id, name: name.trim(), style: structuredClone(style), isDefault: false });
      if (isDefault) only(id);
      return all();
    },
    async updateTemplate(id, { name, style, isDefault }) {
      const template = found(id);
      if (name !== undefined) template.name = name.trim();
      if (style !== undefined) template.style = structuredClone(style);
      if (isDefault === true) only(id);
      if (isDefault === false) found(id).isDefault = false;
      return all();
    },
    async deleteTemplate(id) {
      found(id);
      templates = templates.filter((one) => one.id !== id);
      return all();
    },
  };
}
