<?php

namespace Cases;

class IncludeThisComponent
{
    public $currencies = ['usd', 'eur'];

    public function render($path)
    {
        $render = \Closure::bind(function ($__path, $__data) {
            extract($__data, EXTR_SKIP);
            include $__path;
            return $seen;
        }, $this, $this);
        return $render($path, ['label' => 'x']);
    }
}

class IncludeThis
{
    public function run()
    {
        return (new IncludeThisComponent())->render(__DIR__ . '/inc/this_view.php');
    }
}
