use super::*;

impl Shared for Novel {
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
        (!self.blocks.is_empty()).then(|| self.entry().key())
    }

    fn spot(&self) -> f32 {
        company::spot_in(&self.list, 0)
    }

    fn go(&mut self, spot: f32, cx: &mut Context<Self>) {
        company::scroll_to_spot(&self.list, 0, spot);
        self.passed(cx);
    }

    fn turn(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.step(forward, window, cx);
    }

    fn flows(&self) -> bool {
        true
    }

    fn lend(&self) -> (Book, Contents) {
        let drawn = self.blocks.iter().filter(|block| block.kind == BlockKind::Image);
        let missing = || Origin::File(std::path::PathBuf::new().into());
        let pictures = drawn.map(|block| self.picture(block).map_or_else(missing, |key| key.origin)).collect();
        let contents = Contents::Text { blocks: self.blocks.clone(), pictures };
        (company::lent(&self.work, &self.entries, self.ix), contents)
    }

    fn called(&self, spot: f32) -> String {
        let last = self.blocks.len().saturating_sub(1).max(1) as f32;
        format!("{:.0}%", ((spot - 1.) / last).clamp(0., 1.) * 100.)
    }
}
