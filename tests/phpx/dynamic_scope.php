<?php

namespace Cases;

class DynamicScope
{
    private function render($path, $data)
    {
        extract($data, EXTR_SKIP);
        include $path;
        return [$rendered, $extra, isset($missing), array_keys(get_defined_vars())];
    }

    public function run()
    {
        $dir = __DIR__ . '/inc';
        $first = $this->render($dir . '/view.php', ['name' => 'ada', 'title' => 'Hello']);
        $second = $this->render($dir . '/view.php', ['name' => 'bob']);
        $varName = 'dynamic';
        $$varName = 42;
        return [$first, $second, $dynamic];
    }
}
