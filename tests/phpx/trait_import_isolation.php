<?php

namespace Cases;

use Cases\Concerns\MakesWidgets;

require_once __DIR__ . '/inc/trait_imports.php';

class Widget
{
}

class TraitImportIsolation
{
    use MakesWidgets;

    protected static string $widgetClass = Widget::class;

    public function run()
    {
        return [static::$widgetClass, $this->makeWidget(), Widget::class];
    }
}
