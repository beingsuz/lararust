<?php

namespace App\Livewire\Probe;

use Livewire\Attributes\Validate;
use Livewire\Component;

class Form extends Component
{
    #[Validate('required|email')]
    public string $email = '';

    #[Validate('required|min:3')]
    public string $first_name = '';

    public bool $saved = false;

    public function save()
    {
        $this->validate();

        if ($this->email === 'taken@example.com') {
            $this->addError('email', 'That email is taken.');

            return;
        }

        $this->saved = true;
    }

    public function render()
    {
        return view('probe.form')->layout('probe.layout');
    }
}
