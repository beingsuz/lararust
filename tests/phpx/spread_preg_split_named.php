<?php

namespace Cases;

class SpreadPregSplitNamed
{
    private function ids()
    {
        return ['form.type-required'];
    }

    public function run()
    {
        $bag = null;
        $attrs = [];
        $attrs['aria-describedby'] = implode(' ', array_unique([
            ...$this->ids(),
            ...preg_split('/\s+/', trim($bag ?? ''), flags: PREG_SPLIT_NO_EMPTY),
        ]));
        return [$attrs, preg_split('/\s+/', '', flags: PREG_SPLIT_NO_EMPTY)];
    }
}
