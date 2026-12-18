<?php

namespace Cases;

class InlineHtmlInclude
{
    private function render($path, $data)
    {
        extract($data);
        ob_start();
        include $path;
        return ob_get_clean();
    }

    public function run()
    {
        return $this->render(__DIR__ . '/inc/inline_view.php', ['lang' => 'en', 'token' => 'T', 'title' => 'P', 'show' => true, 'items' => [1, 2]]);
    }
}
