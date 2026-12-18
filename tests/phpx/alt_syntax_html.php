<?php

namespace Cases;

class AltSyntaxHtml
{
    private function render($vars)
    {
        extract($vars);
        ob_start();
        include __DIR__ . '/inc/alt_syntax.php';
        return ob_get_clean();
    }

    public function run()
    {
        $base = ['xs' => [1, 2], 'c' => false, 's' => 1];
        return [
            $this->render(['a' => true, 'b' => false] + $base),
            $this->render(['a' => false, 'b' => true] + $base),
            $this->render(['a' => false, 'b' => false, 's' => 2] + $base),
        ];
    }
}
