<?php

namespace Cases;

class CoerceLabel
{
    public $label = 'unset';

    public function label(string|\Stringable|\Closure|null $label)
    {
        $this->label = $label;
        return $this;
    }

    public function count(int $n)
    {
        return $n;
    }

    public function ratio(float $f)
    {
        return $f;
    }

    public function flag(?bool $b)
    {
        return $b;
    }

    public function text(string $s = 'd')
    {
        return $s;
    }
}

class ParamScalarCoercion
{
    public function run()
    {
        $c = new CoerceLabel();
        return [
            $c->label(false)->label,
            $c->label(null)->label,
            $c->label(12)->label,
            $c->count('5'),
            $c->count(7.0),
            $c->ratio(3),
            $c->flag(1),
            $c->flag(null),
            $c->text(1.5),
            $c->text(),
        ];
    }
}
