use super::*;

impl Shared for Reader {
    fn company(&self) -> &Company {
        &self.company
    }

    fn company_mut(&mut self) -> &mut Company {
        &mut self.company
    }

    fn keys(&self) -> &FocusHandle {
        &self.focus
    }

    fn chapter(&self) -> Option<String> {
        (!self.pages.is_empty()).then(|| self.entry().key())
    }

    fn spot(&self) -> f32 {
        if !self.strip() {
            return if self.between { self.pages.len() } else { self.at } as f32;
        }
        company::spot_in(&self.list, self.parts.get(self.part).map_or(0, |part| part.base))
    }

    fn go(&mut self, spot: f32, cx: &mut Context<Self>) {
        if self.strip() {
            let part = &self.parts[self.part];
            company::scroll_to_spot(&self.list, part.base, spot.min(part.pages.len() as f32));
            return self.passed(cx);
        }
        let page = spot as usize;
        if page >= self.pages.len() {
            if !self.between {
                self.slide_in(true);
                self.show_between(cx);
            }
        } else if self.between || !self.together(self.at).contains(&page) {
            self.slide_in(page > self.at);
            self.turn_to(page, cx);
        }
    }

    fn turn(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.step(forward, window, cx);
    }

    fn view(&self) -> View {
        (self.zoom, self.second, self.pan)
    }

    fn set_view(&mut self, view: View) {
        (self.zoom, self.second, self.pan) = view;
    }

    fn flows(&self) -> bool {
        self.strip()
    }

    fn lend(&self) -> (Book, Contents) {
        let pages = self.pages.iter().map(|page| page.origin.clone()).collect();
        let book = Book {
            strip: self.strip(),
            right_to_left: self.right_to_left,
            ..company::lent(&self.work, &self.entries, self.ix)
        };
        (book, Contents::Pages(pages))
    }

    fn called(&self, spot: f32) -> String {
        format!("{} / {}", (spot as usize + 1).min(self.pages.len()), self.pages.len())
    }
}
