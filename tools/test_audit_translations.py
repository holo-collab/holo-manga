import unittest
from pathlib import Path

from audit_translations import candidates, render


class AuditTest(unittest.TestCase):
    def scan(self, source, name="crates/ui/src/example.rs"):
        return list(candidates(Path(name), source, {"Retry", "Try again"}))

    def test_flags_reused_english_and_missing_templates(self):
        rows = self.scan('''r.text(batch, "Retry");
            draw_button(st.tr("Retry"));
            toast(format!("Added {count} items"));
            st.tr("New message");''')
        self.assertEqual([row[-1] for row in rows], ["Retry", "Added {count} items", "New message"])
        self.assertEqual(rows[0][2], "In catalog")
        self.assertEqual(rows[1][3], "Formatted")
        self.assertEqual(rows[2][0], "Lookup absent from catalog")

    def test_skips_tests_and_comments_but_keeps_later_code(self):
        rows = self.scan('''// "Hidden comment"
            #[cfg(all(test, feature = "wgpu"))]
            mod board { fn show() { draw_button("Demo only"); } }
            #[test] fn example() { assert_eq!("Foo", "Bar"); }
            r.text(batch, "Visible text");''')
        self.assertEqual([r[-2:] for r in rows], [(5, "Visible text")])

    def test_android_and_ios(self):
        template = 'Checking for new ${if (anime) "episodes" else "chapters"} ($done of $total)'
        rows = self.scan('val title = "' + template + '"\ntext = uiText("Retry")', 'android/Notify.kt')
        self.assertEqual([r[-1] for r in rows], [template])
        self.assertFalse(self.scan('self.messages[@"Try again"] ?: @"Try again";', 'crates/ios/web.m'))

    def test_report_escapes_screen_text(self):
        report = render(self.scan('r.text(batch, "Use <strong> tags");'), 1)
        self.assertIn('Use &lt;strong&gt; tags', report)
        self.assertNotIn('Use <strong> tags', report)


if __name__ == '__main__':
    unittest.main()
