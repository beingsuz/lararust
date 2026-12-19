<?php

namespace App\Livewire\Probe;

use Livewire\Component;

class Child extends Component
{
    public string $label = '';

    public int $clicks = 0;

    public function mount(string $label, int $start = 0)
    {
        $this->label = $label;
        $this->clicks = $start;
    }

    public function click()
    {
        $this->clicks++;
    }

    public function render()
    {
        return view('probe.child');
    }
}
