<?php

namespace Cases\Concerns;

use Cases\Other\Widget;

trait MakesWidgets
{
    public function makeWidget()
    {
        return Widget::class;
    }
}
